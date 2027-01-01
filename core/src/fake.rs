//! A fake upsd for the tests: a server on this computer that speaks the part of the NUT protocol
//! ups-gui uses, with a UPS whose state the test changes as it goes. A blackout, a battery that
//! runs out, a driver that goes silent and a server that is gone are tried through the real
//! client, with no UPS and nothing unplugged.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::os::fd::OwnedFd;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

/// The address the fake listens on: this computer only, on a port the system picks.
const ADDRESS: &str = "127.0.0.1:0";

/// The host a test gives the client to reach the fake.
pub const HOST: &str = "127.0.0.1";

// ---------------------------
//   Shared
// ---------------------------
/// What the fake answers with, which the test changes while the server runs.
#[derive(Default)]
struct Shared {
    /// Every UPS, by its name, with its variables.
    upses: BTreeMap<String, BTreeMap<String, String>>,
    /// The error every LIST VAR is answered with, when there is one: "DATA-STALE" and the like.
    error: Option<String>,
    /// Whether a connection is closed as soon as it is made.
    hangs_up: bool,
    /// The addresses of the upsmons logged in to every UPS; None for an upsd that does not tell.
    clients: Option<Vec<String>>,
}

// ---------------------------
//   FakeUpsd
// ---------------------------
/// The fake server. It stops when it is dropped.
pub struct FakeUpsd {
    /// The port it listens on.
    port: u16,
    /// What it answers with.
    shared: Arc<Mutex<Shared>>,
    /// Set to have it stop.
    stopping: Arc<AtomicBool>,
    /// Its thread; None once stopped.
    thread: Option<JoinHandle<()>>,
}

// ---------------------------
//   FakeUpsd impl
// ---------------------------
impl FakeUpsd {
    /// Starts a fake upsd with no UPS.
    pub fn start() -> Self {
        let listener = TcpListener::bind(ADDRESS).expect("a port on this computer");
        let port = listener.local_addr().expect("the address of the listener").port();
        let shared: Arc<Mutex<Shared>> = Arc::default();
        let stopping = Arc::new(AtomicBool::new(false));
        let (answers, stop) = (Arc::clone(&shared), Arc::clone(&stopping));
        let thread = thread::spawn(move || {
            for stream in listener.incoming() {
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                if let Ok(stream) = stream {
                    serve(stream, &answers);
                }
            }
            // Closing it is not enough: a process another test is starting has a copy of it for a
            // moment, and the port would still take connections.
            let _ = TcpStream::from(OwnedFd::from(listener)).shutdown(Shutdown::Both);
        });
        Self {
            port,
            shared,
            stopping,
            thread: Some(thread),
        }
    }

    /// Starts a fake upsd with one UPS of that name, on line and full.
    pub fn with_ups(name: &str) -> Self {
        let fake = Self::start();
        for (key, value) in [
            ("ups.status", "OL"),
            ("battery.charge", "100"),
            ("battery.runtime", "1800"),
            ("ups.load", "20"),
            ("input.voltage", "230.0"),
        ] {
            fake.set(name, key, value);
        }
        fake
    }

    /// The port it listens on.
    pub fn port(&self) -> u16 {
        self.port
    }

    /// Sets a variable of a UPS, which is added when it is new.
    pub fn set(&self, ups: &str, key: &str, value: &str) {
        self.change(|shared| {
            shared
                .upses
                .entry(ups.to_string())
                .or_default()
                .insert(key.to_string(), value.to_string());
        });
    }

    /// Has every LIST VAR answered with an error of upsd, or with the variables again for None.
    pub fn fail(&self, error: Option<&str>) {
        self.change(|shared| shared.error = error.map(str::to_string));
    }

    /// Has every connection closed as soon as it is made, or served again.
    pub fn hang_up(&self, hangs_up: bool) {
        self.change(|shared| shared.hangs_up = hangs_up);
    }

    /// Has upsmons of those addresses logged in to every UPS.
    pub fn log_in(&self, clients: &[&str]) {
        self.change(|shared| shared.clients = Some(clients.iter().map(|client| (*client).to_string()).collect()));
    }

    /// Stops the server: its port answers no more.
    pub fn stop(&mut self) {
        let Some(thread) = self.thread.take() else { return };
        self.stopping.store(true, Ordering::Relaxed);
        // A connection wakes the thread, which waits for one.
        let _ = TcpStream::connect((HOST, self.port));
        let _ = thread.join();
    }

    /// Changes what the fake answers with.
    fn change(&self, change: impl FnOnce(&mut Shared)) {
        change(&mut self.shared.lock().expect("the answers of the fake"));
    }
}

// ---------------------------
//   Drop for FakeUpsd
// ---------------------------
impl Drop for FakeUpsd {
    fn drop(&mut self) {
        self.stop();
    }
}

// ---------------------------
//   serve
// ---------------------------
/// Answers the commands of one connection, until LOGOUT or its end.
fn serve(stream: TcpStream, shared: &Mutex<Shared>) {
    if shared.lock().is_ok_and(|shared| shared.hangs_up) {
        let _ = stream.shutdown(Shutdown::Both);
        return;
    }
    let Ok(mut writer) = stream.try_clone() else { return };
    for line in BufReader::new(stream).lines() {
        let Ok(line) = line else { return };
        let words: Vec<&str> = line.split_whitespace().collect();
        let answer = match (words.as_slice(), shared.lock()) {
            (["LIST", "UPS"], Ok(shared)) => {
                let mut rows = String::new();
                for name in shared.upses.keys() {
                    rows.push_str(&row(&["UPS", name, "\"A fake UPS\""]));
                }
                format!("BEGIN LIST UPS\n{rows}END LIST UPS\n")
            }
            (["LIST", "VAR", name], Ok(shared)) => match (&shared.error, shared.upses.get(*name)) {
                (Some(error), _) => format!("ERR {error}\n"),
                (None, None) => "ERR UNKNOWN-UPS\n".to_string(),
                (None, Some(vars)) => {
                    let mut rows = String::new();
                    for (key, value) in vars {
                        rows.push_str(&row(&["VAR", name, key, &format!("\"{value}\"")]));
                    }
                    format!("BEGIN LIST VAR {name}\n{rows}END LIST VAR {name}\n")
                }
            },
            (["LIST", "CLIENT", name], Ok(shared)) => shared.clients.as_ref().map_or_else(
                || "ERR UNKNOWN-COMMAND\n".to_string(),
                |clients| {
                    let rows: String = clients.iter().map(|client| row(&["CLIENT", name, client])).collect();
                    format!("BEGIN LIST CLIENT {name}\n{rows}END LIST CLIENT {name}\n")
                },
            ),
            (["LOGOUT"], _) => {
                let _ = writer.write_all(b"OK Goodbye\n");
                return;
            }
            _ => "ERR UNKNOWN-COMMAND\n".to_string(),
        };
        if writer.write_all(answer.as_bytes()).is_err() {
            return;
        }
    }
}

/// A row of a list: its words, and the end of the line.
fn row(words: &[&str]) -> String {
    words.join(" ") + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alerts::Alerts;
    use crate::config::{Config, ShutdownWhen};
    use crate::nut::{self, Cause, Level, UpsData};
    use crate::shutdown::{Keeper, Readiness, Step};
    use crate::view::View;

    /// A reading of the fake as the tray icon takes it: the data, or the failure in words.
    fn read(fake: &FakeUpsd, ups: &str) -> Result<UpsData, String> {
        nut::fetch(HOST, fake.port(), ups)
            .map(|reading| reading.data)
            .map_err(|failure| failure.text)
    }

    /// The cause a reading of the fake fails for.
    fn cause(fake: &FakeUpsd, ups: &str) -> Cause {
        nut::fetch(HOST, fake.port(), ups).expect_err("a failed reading").cause
    }

    #[test]
    fn a_reading_tells_whether_the_upsmon_of_this_computer_watches() {
        let upsd = FakeUpsd::start();
        upsd.set("ups", "ups.status", "OL");
        let watched = || nut::fetch(HOST, upsd.port(), "ups").unwrap().data.watched;
        // An upsd that does not know the question.
        assert_eq!(watched(), None);
        upsd.log_in(&[]);
        assert_eq!(watched(), Some(false));
        // Another computer of the same UPS: it turns itself off, not this one.
        upsd.log_in(&["192.0.2.7"]);
        assert_eq!(watched(), Some(false));
        for own in ["127.0.0.1", "::1", "::ffff:127.0.0.1"] {
            upsd.log_in(&["192.0.2.7", own]);
            assert_eq!(watched(), Some(true), "{own}");
        }
    }

    #[test]
    fn a_blackout_is_followed_from_the_wire_to_the_notifications() {
        let fake = FakeUpsd::with_ups("trial");
        let mut alerts = Alerts::new(true);
        let first = read(&fake, "").unwrap();
        assert_eq!((first.name.as_str(), first.level()), ("trial", Level::Online));
        assert!(alerts.observe(&Ok(first), 5).is_none());

        // The power goes.
        fake.set("trial", "ups.status", "OB DISCHRG");
        fake.set("trial", "battery.charge", "90");
        fake.set("trial", "battery.runtime", "900");
        let lost = alerts.observe(&read(&fake, "trial"), 5).unwrap();
        assert_eq!(lost.text, "The power is out\nOn battery · 90\u{a0}% · 15 min");
        assert!(lost.critical && lost.lasting);

        // The battery runs down: little runtime first, then almost empty.
        fake.set("trial", "battery.charge", "40");
        fake.set("trial", "battery.runtime", "240");
        assert_eq!(
            alerts.observe(&read(&fake, "trial"), 5).unwrap().text,
            "About 4 min of battery left\nThe power is still out: save your work."
        );
        fake.set("trial", "ups.status", "OB DISCHRG LB");
        fake.set("trial", "battery.charge", "12");
        let low = read(&fake, "trial").unwrap();
        assert_eq!(low.level(), Level::LowBattery);
        assert_eq!(
            alerts.observe(&Ok(low), 5).unwrap().text,
            "The battery is almost empty\nOn battery, battery almost empty · 12\u{a0}% · 4 min. Save your work and shut down now."
        );

        // The power is back.
        fake.set("trial", "ups.status", "OL CHRG");
        let back = alerts.observe(&read(&fake, "trial"), 5).unwrap();
        assert_eq!((back.text.as_str(), back.lasting), ("The power is back", false));
        assert!(alerts.observe(&read(&fake, "trial"), 5).is_none());
    }

    #[test]
    fn a_blackout_is_followed_from_the_wire_to_the_shutdown() {
        let fake = FakeUpsd::with_ups("trial");
        let mut keeper = Keeper::default();
        let mut cfg = Config {
            shutdown: ShutdownWhen::Charge,
            shutdown_charge: 50,
            ..Config::default()
        };
        assert_eq!(keeper.observe(&read(&fake, ""), &cfg, 0), Step::Idle);
        fake.set("trial", "ups.status", "OB DISCHRG");
        fake.set("trial", "battery.charge", "50.4");
        assert_eq!(keeper.observe(&read(&fake, ""), &cfg, 2), Step::Idle);
        fake.set("trial", "battery.charge", "49.8");
        assert!(matches!(keeper.observe(&read(&fake, ""), &cfg, 4), Step::Announce(_)));
        // The computer sharing the UPS may go off before this one: the countdown goes on.
        fake.hang_up(true);
        assert_eq!(keeper.observe(&read(&fake, ""), &cfg, 20), Step::Idle);
        assert_eq!(keeper.observe(&read(&fake, ""), &cfg, 34), Step::Now { again: false });

        // By the order of NUT, the charge counts for nothing.
        fake.hang_up(false);
        cfg.shutdown = ShutdownWhen::Fsd;
        let mut keeper = Keeper::default();
        assert_eq!(keeper.observe(&read(&fake, ""), &cfg, 0), Step::Idle);
        fake.set("trial", "ups.status", "FSD OB DISCHRG LB");
        assert!(matches!(keeper.observe(&read(&fake, ""), &cfg, 2), Step::Announce(_)));
        assert_eq!(keeper.observe(&read(&fake, ""), &cfg, 7), Step::Now { again: false });
    }

    #[test]
    fn a_ups_that_goes_silent_is_told_and_so_is_its_return() {
        let fake = FakeUpsd::with_ups("trial");
        let mut alerts = Alerts::new(true);
        assert!(alerts.observe(&read(&fake, ""), 5).is_none());

        // The driver loses the UPS: upsd answers that its data are stale.
        fake.fail(Some("DATA-STALE"));
        assert_eq!(cause(&fake, ""), Cause::Driver);
        assert!(alerts.observe(&read(&fake, ""), 5).is_none());
        assert!(alerts.observe(&read(&fake, ""), 5).is_none());
        let lost = alerts.observe(&read(&fake, ""), 5).unwrap();
        assert_eq!(
            lost.text,
            "Communication with the UPS lost\nStale data: the driver of the UPS does not answer"
        );
        fake.fail(Some("DRIVER-NOT-CONNECTED"));
        assert_eq!(cause(&fake, ""), Cause::Driver);

        fake.fail(None);
        let back = alerts.observe(&read(&fake, ""), 5).unwrap();
        assert_eq!(back.text, "Communication with the UPS restored");
    }

    #[test]
    fn each_failure_of_the_server_has_its_cause() {
        let mut fake = FakeUpsd::start();
        assert_eq!(cause(&fake, ""), Cause::NoUps);

        fake.set("office", "ups.status", "OL");
        fake.set("lab", "ups.status", "OL");
        // The UPSes come in the order of their names.
        assert_eq!(
            cause(&fake, "attic"),
            Cause::NotFound(vec!["lab".to_string(), "office".to_string()])
        );
        let reading = nut::fetch(HOST, fake.port(), "office").unwrap();
        assert_eq!(reading.available, ["lab", "office"]);

        fake.fail(Some("ACCESS-DENIED"));
        assert_eq!(cause(&fake, "office"), Cause::Denied);
        fake.fail(None);

        // A server that hangs up, then one that is gone.
        fake.hang_up(true);
        assert_eq!(cause(&fake, "office"), Cause::Other);
        fake.stop();
        assert_eq!(cause(&fake, "office"), Cause::NoServer);
    }

    #[test]
    fn a_window_shows_the_reading_or_the_way_out() {
        let fake = FakeUpsd::with_ups("trial");
        let cfg = Config {
            host: HOST.to_string(),
            port: fake.port(),
            ..Config::default()
        };
        let good = View::new(nut::fetch(&cfg.host, cfg.port, &cfg.ups), &cfg, Readiness::default());
        assert_eq!(
            (good.error, good.charge, good.status.as_str()),
            (None, Some(100), "Everything is fine")
        );

        fake.fail(Some("DATA-STALE"));
        let failed = View::new(nut::fetch(&cfg.host, cfg.port, &cfg.ups), &cfg, Readiness::default());
        assert_eq!(failed.guide.title, "The driver of the UPS does not answer");
        // How many steps follow depends on the NUT of the computer the test runs on.
        assert!(failed.guide.steps.iter().any(|step| step.starts_with("Check the cable")));
    }
}
