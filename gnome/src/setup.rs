//! The guided setup: a page over the overview that asks where the UPS is and when to shut down,
//! says what is going to happen, does it, and ends with a trial. What it does is in the core of
//! ups-gui; here are its questions, one after the other.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::thread;

use adw::prelude::*;
use futures_util::StreamExt;
use gtk::glib;
use ups_gui_core::config::{self, Config, SHUTDOWN_CHARGES, SHUTDOWN_TIMES};
use ups_gui_core::i18n::{t, tf};
use ups_gui_core::setup::{self, Outcome, Plan, Proof, When};
use ups_gui_core::usb::{self, Device};
use ups_gui_core::view::View;

use crate::window::{choice, combo, describe, scrolled, small_print, unspoken, Ui, Voice, MARGIN};

/// Seconds between two looks at what is plugged in.
const LOOK_EVERY: u32 = 2;

/// The size of the icon that says how it went.
const END_ICON: i32 = 64;

// ---------------------------
//   Step
// ---------------------------
/// Where the setup is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    /// Where the UPS is plugged in.
    Place,
    /// When to shut down.
    Shutdown,
    /// What is going to be done.
    Review,
    /// It is being done.
    Working,
    /// It did not work.
    Failed,
    /// It worked: the trial.
    Ready,
}

// ---------------------------
//   Step impl
// ---------------------------
impl Step {
    /// The name its page has in the stack.
    fn name(self) -> &'static str {
        match self {
            Self::Place => "place",
            Self::Shutdown => "shutdown",
            Self::Review => "review",
            Self::Working => "working",
            Self::Failed | Self::Ready => "end",
        }
    }
}

// ---------------------------
//   News
// ---------------------------
/// What the thread that does the work tells.
pub enum News {
    /// It starts a step.
    Step(String),
    /// It is over.
    End(Outcome),
}

// ---------------------------
//   Wizard
// ---------------------------
/// The page of the guided setup.
pub struct Wizard {
    /// The page itself.
    pub page: adw::NavigationPage,
    /// The window it is in.
    ui: Rc<Ui>,
    /// What a screen reader is to say of it.
    voice: Voice,
    /// Where it is.
    step: Cell<Step>,
    /// Whether it was opened to change when to shut down.
    changing: Cell<bool>,
    /// The questions, and what comes of them.
    stack: gtk::Stack,
    /// The buttons at its foot.
    buttons: gtk::ActionBar,
    /// Goes back to the question before.
    back: gtk::Button,
    /// Goes on.
    next: gtk::Button,
    /// The UPSes plugged into this computer.
    devices: RefCell<Vec<Device>>,
    /// The row of a UPS of this computer.
    here: adw::ActionRow,
    /// Whether it is of another computer.
    there: gtk::CheckButton,
    /// The list of those found, when they are more than one, and what holds it.
    several: (adw::PreferencesGroup, RefCell<Option<adw::ComboRow>>),
    /// What to do with a UPS that is not by USB.
    not_usb: gtk::Label,
    /// The other computer.
    server: adw::EntryRow,
    /// The choice of a charge to shut down at, and the charge.
    at_charge: (gtk::CheckButton, adw::SpinRow),
    /// The choice of a time on battery to shut down after, and its minutes.
    after_time: (gtk::CheckButton, adw::SpinRow),
    /// The choice to do it when the UPS says so.
    at_low: gtk::CheckButton,
    /// The choice not to.
    stay_on: gtk::CheckButton,
    /// What is going to be done.
    lines: gtk::ListBox,
    /// The command that does the same, and what holds it.
    command: (gtk::Label, gtk::Expander),
    /// The step the work is at.
    progress: gtk::Label,
    /// How it went: an icon, a title, what went wrong.
    end: (gtk::Image, gtk::Label, gtk::Label),
    /// The state of the UPS, once it works.
    state: gtk::Label,
    /// The trial: the whole of it, what to check first, and what to do now.
    trial: (gtk::Box, gtk::Label, gtk::Label),
    /// Where the trial is, and the charge this computer shuts down at.
    proof: Cell<(Proof, Option<u8>)>,
}

// ---------------------------
//   Parts
// ---------------------------
/// A column of widgets, one under the other.
fn column(parts: &[&gtk::Widget]) -> gtk::Box {
    let column = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(MARGIN)
        .build();
    for part in parts {
        column.append(*part);
    }
    column
}

/// A line of text that wraps.
fn paragraph(text: &str) -> gtk::Label {
    gtk::Label::builder().label(text).wrap(true).xalign(0.0).build()
}

/// The title of a question.
fn heading(text: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .wrap(true)
        .xalign(0.0)
        .css_classes(["title-2"])
        .accessible_role(gtk::AccessibleRole::Heading)
        .build()
}

/// A choice with a number in it: who sets the number makes the choice.
fn choice_of(
    title: &str,
    (least, most): (u32, u32),
    step: f64,
    with: Option<&gtk::CheckButton>,
) -> (gtk::CheckButton, adw::SpinRow) {
    let button = gtk::CheckButton::builder().valign(gtk::Align::Center).build();
    button.set_group(with);
    button.update_property(&[gtk::accessible::Property::Label(title)]);
    let row = adw::SpinRow::with_range(f64::from(least), f64::from(most), step);
    row.set_title(title);
    row.add_prefix(&button);
    let chosen = button.clone();
    row.connect_value_notify(move |_| chosen.set_active(true));
    (button, row)
}

/// A group of rows.
fn group(rows: &[&gtk::Widget]) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::new();
    for row in rows {
        group.add(*row);
    }
    group
}

// ---------------------------
//   Wizard impl
// ---------------------------
impl Wizard {
    /// The guided setup at its first question, which looks for a UPS while it is shown.
    pub fn new(ui: &Rc<Ui>) -> Rc<Self> {
        let saved = ui.saved();
        let remote = !saved.is_local();
        let (here, here_button) = choice(t("setup.here"), t("setup.searching"), !remote, None);
        // What a device calls itself is no markup.
        here.set_use_markup(false);
        let (there_row, there) = choice(t("setup.there"), t("setup.there_note"), remote, Some(&here_button));
        let server = adw::EntryRow::builder()
            .title(t("setup.server"))
            .text(if remote { saved.host.as_str() } else { "" })
            .visible(remote)
            .build();
        let several = adw::PreferencesGroup::new();
        several.set_visible(false);
        let not_usb = small_print();
        not_usb.set_label(t("setup.not_usb"));
        let place = column(&[
            heading(t("setup.where")).upcast_ref(),
            paragraph(t("setup.where_note")).upcast_ref(),
            group(&[here.upcast_ref(), there_row.upcast_ref(), server.upcast_ref()]).upcast_ref(),
            several.upcast_ref(),
            not_usb.upcast_ref(),
        ]);

        let (lowest, highest) = SHUTDOWN_CHARGES;
        let at_charge = choice_of(t("setup.at_charge"), (lowest.into(), highest.into()), 5.0, None);
        let after_time = choice_of(t("setup.after_time"), SHUTDOWN_TIMES, 1.0, Some(&at_charge.0));
        after_time.1.set_subtitle(t("settings.shutdown_minutes"));
        let (low_row, at_low) = choice(t("setup.at_low"), t("setup.at_low_note"), false, Some(&at_charge.0));
        let (stay_row, stay_on) = choice(t("setup.stay_on"), t("setup.stay_on_note"), false, Some(&at_charge.0));
        let shutdown = column(&[
            heading(t("setup.shutdown")).upcast_ref(),
            paragraph(t("setup.shutdown_note")).upcast_ref(),
            group(&[
                at_charge.1.upcast_ref(),
                after_time.1.upcast_ref(),
                low_row.upcast_ref(),
                stay_row.upcast_ref(),
            ])
            .upcast_ref(),
        ]);

        let lines = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["boxed-list"])
            .build();
        let command = gtk::Label::builder()
            .wrap(true)
            .xalign(0.0)
            .selectable(true)
            .css_classes(["monospace"])
            .build();
        let by_hand = gtk::Expander::builder().label(t("setup.by_hand")).child(&command).build();
        let review = column(&[
            heading(t("setup.review")).upcast_ref(),
            lines.upcast_ref(),
            paragraph(t("setup.password")).upcast_ref(),
            by_hand.upcast_ref(),
        ]);

        let progress = gtk::Label::builder()
            .wrap(true)
            .justify(gtk::Justification::Center)
            .css_classes(["title-2"])
            .build();
        let spinner = gtk::Spinner::builder().spinning(true).height_request(32).build();
        let note = paragraph(t("setup.working_note"));
        note.set_halign(gtk::Align::Center);
        let working = column(&[spinner.upcast_ref(), progress.upcast_ref(), note.upcast_ref()]);
        working.set_valign(gtk::Align::Center);

        let icon = gtk::Image::builder().pixel_size(END_ICON).build();
        unspoken(&icon);
        let title = heading("");
        title.set_xalign(0.5);
        title.set_justify(gtk::Justification::Center);
        let problem = paragraph("");
        problem.set_selectable(true);
        let state = gtk::Label::builder().wrap(true).css_classes(["dim-label"]).build();
        let first = paragraph("");
        let now = gtk::Label::builder()
            .wrap(true)
            .xalign(0.0)
            .css_classes(["heading"])
            .accessible_role(gtk::AccessibleRole::Status)
            .build();
        let trial = column(&[heading(t("setup.proof")).upcast_ref(), first.upcast_ref(), now.upcast_ref()]);
        let end = column(&[
            icon.upcast_ref(),
            title.upcast_ref(),
            problem.upcast_ref(),
            state.upcast_ref(),
            trial.upcast_ref(),
        ]);

        let stack = gtk::Stack::new();
        for (step, content) in [
            (Step::Place, &place),
            (Step::Shutdown, &shutdown),
            (Step::Review, &review),
            (Step::Working, &working),
            (Step::Ready, &end),
        ] {
            stack.add_named(&scrolled(content), Some(step.name()));
        }
        let back = gtk::Button::with_label(t("setup.back"));
        // The button in the header has the same name, and leaves the setup.
        describe(&back, t("setup.back_note"));
        let next = gtk::Button::builder().css_classes(["suggested-action"]).build();
        let buttons = gtk::ActionBar::new();
        buttons.pack_start(&back);
        buttons.pack_end(&next);
        let view = adw::ToolbarView::new();
        view.add_top_bar(&adw::HeaderBar::new());
        view.set_content(Some(&stack));
        view.add_bottom_bar(&buttons);

        let wizard = Rc::new(Self {
            page: adw::NavigationPage::builder()
                .title(t("setup.title"))
                .tag("setup")
                .child(&view)
                .build(),
            ui: Rc::clone(ui),
            voice: Voice::default(),
            step: Cell::new(Step::Place),
            changing: Cell::default(),
            stack,
            buttons,
            back,
            next,
            devices: RefCell::default(),
            here,
            there,
            several: (several, RefCell::default()),
            not_usb,
            server,
            at_charge,
            after_time,
            at_low,
            stay_on,
            lines,
            command: (command, by_hand),
            progress,
            end: (icon, title, problem),
            state,
            trial: (trial, first, now),
            proof: Cell::default(),
        });
        wizard.connect();
        wizard.look(true);
        wizard.show(Step::Place);
        wizard
    }

    /// Goes to the question on the shutdown, for who opened the setup to change it: the UPS is known
    /// already, unless there are more than one.
    pub fn ask_shutdown(self: &Rc<Self>) {
        // At work, it goes on and shows how far it is.
        if self.step.get() == Step::Working {
            return;
        }
        self.changing.set(true);
        if self.step.get() != Step::Place {
            self.show(Step::Place);
            self.look(true);
        }
        if !self.there.is_active() && self.devices.borrow().len() == 1 {
            self.forward();
        }
    }

    /// Ties the buttons and the choices to what they do. None of them keeps the page alive: it is
    /// gone once it is left.
    fn connect(self: &Rc<Self>) {
        let wizard = Rc::downgrade(self);
        self.next.connect_clicked(move |_| {
            if let Some(wizard) = wizard.upgrade() {
                wizard.forward();
            }
        });
        let wizard = Rc::downgrade(self);
        self.back.connect_clicked(move |_| {
            if let Some(wizard) = wizard.upgrade() {
                wizard.show(match wizard.step.get() {
                    Step::Review => Step::Shutdown,
                    _ => Step::Place,
                });
            }
        });
        let wizard = Rc::downgrade(self);
        self.there.connect_toggled(move |button| {
            if let Some(wizard) = wizard.upgrade() {
                wizard.server.set_visible(button.is_active());
                wizard.look(true);
                if button.is_active() {
                    wizard.server.grab_focus();
                }
            }
        });
        let wizard = Rc::downgrade(self);
        self.server.connect_changed(move |_| {
            if let Some(wizard) = wizard.upgrade() {
                wizard.allow();
            }
        });
        let wizard = Rc::downgrade(self);
        self.server.connect_entry_activated(move |_| {
            if let Some(wizard) = wizard.upgrade().filter(|wizard| wizard.next.is_sensitive()) {
                wizard.forward();
            }
        });
        let wizard = Rc::downgrade(self);
        self.page.connect_shown(move |_| {
            if let Some(wizard) = wizard.upgrade() {
                wizard.tell();
            }
        });
        // A UPS plugged in while the first question is shown shows up by itself.
        let wizard = Rc::downgrade(self);
        glib::timeout_add_seconds_local(LOOK_EVERY, move || match wizard.upgrade() {
            Some(wizard) => {
                if wizard.step.get() == Step::Place && wizard.look(false) && !wizard.there.is_active() {
                    wizard.voice.say(&wizard.page, &[&wizard.here.subtitle().unwrap_or_default()]);
                }
                glib::ControlFlow::Continue
            }
            None => glib::ControlFlow::Break,
        });
    }

    /// Looks for the UPSes plugged in. The page changes when they do, or when it is told to;
    /// whether it did.
    fn look(&self, always: bool) -> bool {
        let devices = usb::connected();
        if devices == *self.devices.borrow() && !always {
            return false;
        }
        self.here.set_subtitle(&match devices.as_slice() {
            [] => t("setup.searching").to_string(),
            [device] => tf("setup.found", &[&device.name]),
            _ => String::new(),
        });
        let (holder, list) = &self.several;
        if let Some(row) = list.take() {
            holder.remove(&row);
        }
        if devices.len() > 1 {
            let names: Vec<&str> = devices.iter().map(|device| device.name.as_str()).collect();
            let row = combo(t("setup.here"), &names, 0);
            holder.add(&row);
            list.replace(Some(row));
        }
        let there = self.there.is_active();
        holder.set_visible(devices.len() > 1 && !there);
        self.not_usb.set_visible(devices.is_empty() && !there);
        self.devices.replace(devices);
        self.allow();
        true
    }

    /// Lets the setup go on from the first question once that has its answer.
    fn allow(&self) {
        let answered = if self.there.is_active() {
            !self.server.text().trim().is_empty()
        } else {
            !self.devices.borrow().is_empty()
        };
        self.next.set_sensitive(answered || self.step.get() != Step::Place);
    }

    /// The UPS of this computer chosen; None for one of another computer.
    fn device(&self) -> Option<Device> {
        if self.there.is_active() {
            return None;
        }
        let at = self.several.1.borrow().as_ref().map_or(0, |row| row.selected() as usize);
        self.devices.borrow().get(at).cloned()
    }

    /// When to shut down, as it is chosen.
    fn when(&self) -> When {
        let (lowest, highest) = SHUTDOWN_CHARGES;
        let charge = self.at_charge.1.value().round().clamp(f64::from(lowest), f64::from(highest)) as u8;
        if self.stay_on.is_active() {
            When::Never
        } else if self.at_low.is_active() {
            When::Low
        } else if self.after_time.0.is_active() {
            When::Time(self.after_time.1.value().round().max(1.0) as u32, charge)
        } else {
            When::Charge(charge)
        }
    }

    /// Puts the choice offered for a UPS in the question on the shutdown.
    fn offer(&self, device: Option<&Device>) {
        let saved = self.ui.saved();
        let now = self.ui.by_nut();
        let when = When::offered(&saved, device, now, self.changing.get());
        let guessed = device.is_some_and(Device::guesses_charge);
        let (by_charge, level) = &self.at_charge;
        level.set_subtitle(if guessed { t("setup.level_guessed") } else { "%" });
        // A number set makes its choice: the one offered is made last.
        level.set_value(f64::from(When::offered_charge(&saved, device, now)));
        self.after_time.1.set_value(f64::from(saved.shutdown_time));
        let chosen = match when {
            When::Charge(_) => by_charge,
            When::Time(..) => &self.after_time.0,
            When::Low => &self.at_low,
            When::Never => &self.stay_on,
        };
        chosen.set_active(true);
    }

    /// The plan for a UPS of this computer.
    fn plan(&self) -> Option<Plan> {
        Some(Plan {
            device: self.device()?,
            when: self.when(),
        })
    }

    /// Shows a step, and the buttons that go with it.
    fn show(&self, step: Step) {
        self.step.set(step);
        self.stack.set_visible_child_name(step.name());
        self.back.set_visible(matches!(step, Step::Shutdown | Step::Review));
        self.buttons.set_revealed(step != Step::Working);
        // Leaving in the middle would not stop it, and would hide how it ends.
        self.page.set_can_pop(step != Step::Working);
        // Hidden while it works, the button keeps its name: a screen reader would say the new one.
        if step != Step::Working {
            self.name_next(step);
        }
        self.allow();
        // The buttons went away with the work: the keyboard finds them again.
        if matches!(step, Step::Failed | Step::Ready) {
            self.next.grab_focus();
        }
        self.tell();
    }

    /// Names the button that goes on after what it does at a step.
    fn name_next(&self, step: Step) {
        let starts = step == Step::Review || (step == Step::Shutdown && self.there.is_active());
        let label = match step {
            Step::Failed => t("setup.retry"),
            Step::Ready => t("setup.finish"),
            _ if starts => t("setup.start"),
            _ => t("setup.next"),
        };
        self.next.set_label(label);
        // The name a screen reader has from the label would stay the first one.
        self.next.reset_relation(gtk::AccessibleRelation::LabelledBy);
        self.next.update_property(&[gtk::accessible::Property::Label(label)]);
    }

    /// Has a screen reader say the step shown: the keyboard is on a button, away from what is new.
    fn tell(&self) {
        if !self.page.is_mapped() {
            return;
        }
        let say = |texts: &[&str]| self.voice.say_afresh(&self.page, texts);
        match self.step.get() {
            Step::Place => say(&[t("setup.where"), t("setup.where_note")]),
            Step::Shutdown => say(&[t("setup.shutdown"), t("setup.shutdown_note")]),
            Step::Review => {
                let lines = self.plan().map(|plan| plan.lines()).unwrap_or_default();
                let mut texts = vec![t("setup.review")];
                texts.extend(lines.iter().map(String::as_str));
                texts.push(t("setup.password"));
                say(&texts);
            }
            Step::Working => say(&[&self.progress.label(), t("setup.working_note")]),
            Step::Failed | Step::Ready => say(&[&self.end.1.label(), &self.end.2.label()]),
        }
    }

    /// Goes on from the step shown.
    fn forward(self: &Rc<Self>) {
        match self.step.get() {
            Step::Place => {
                self.offer(self.device().as_ref());
                self.show(Step::Shutdown);
            }
            Step::Shutdown if self.there.is_active() => self.join(),
            Step::Shutdown => {
                // Pulled out meanwhile: back to where it is looked for.
                let Some(plan) = self.plan() else {
                    return self.show(Step::Place);
                };
                self.lines.remove_all();
                for line in plan.lines() {
                    let row = adw::ActionRow::builder().title(line).use_markup(false).build();
                    self.lines.append(&row);
                }
                self.command.0.set_label(&plan.command());
                // Of a time on battery the command does a part only.
                self.command.1.set_visible(!matches!(plan.when, When::Time(..)));
                self.show(Step::Review);
            }
            Step::Review => self.set_up(),
            Step::Working => {}
            Step::Failed => {
                self.show(Step::Place);
                self.look(true);
            }
            Step::Ready => self.ui.leave_setup(),
        }
    }

    /// Sets NUT up on this computer.
    fn set_up(self: &Rc<Self>) {
        let Some(plan) = self.plan() else {
            return self.show(Step::Place);
        };
        let (ui, when) = (Rc::clone(&self.ui), plan.when);
        let done = plan.clone();
        self.work(
            t("setup.password"),
            move |tell| {
                setup::run(&plan, |step| {
                    let _ = tell.unbounded_send(News::Step(step.to_string()));
                })
            },
            move |outcome| setup::settings_here(&ui.saved(), &done, outcome),
            when,
        );
    }

    /// Looks for the UPS of another computer.
    fn join(self: &Rc<Self>) {
        let (ui, when) = (Rc::clone(&self.ui), self.when());
        let host = self.server.text().trim().to_string();
        let there = host.clone();
        self.work(
            t("setup.looking"),
            move |_| {
                let problem = setup::look(&host, setup::UPSD_PORT);
                let ups = if problem.is_empty() { host } else { String::new() };
                Outcome { ups, problem }
            },
            move |_| setup::settings_there(&ui.saved(), &there, setup::UPSD_PORT, when),
            when,
        );
    }

    /// Does something on a thread of its own, showing each step, and then shows how it went. When
    /// the UPS answers, the settings that `follow` are saved.
    fn work(
        self: &Rc<Self>,
        first: &str,
        job: impl FnOnce(&futures_channel::mpsc::UnboundedSender<News>) -> Outcome + Send + 'static,
        follow: impl FnOnce(&Outcome) -> Config + 'static,
        when: When,
    ) {
        self.progress.set_label(first);
        self.show(Step::Working);
        let (tell, mut told) = futures_channel::mpsc::unbounded::<News>();
        thread::spawn(move || {
            let outcome = job(&tell);
            let _ = tell.unbounded_send(News::End(outcome));
        });
        let wizard = Rc::clone(self);
        glib::spawn_future_local(async move {
            while let Some(news) = told.next().await {
                match news {
                    News::Step(step) => {
                        wizard.progress.set_label(&step);
                        wizard.voice.say_afresh(&wizard.page, &[&step]);
                    }
                    News::End(outcome) => {
                        let cfg = follow(&outcome);
                        return wizard.finish(&outcome, cfg, when);
                    }
                }
            }
        });
    }

    /// Shows how it went. With a UPS that answers the settings are saved, the icon is there from
    /// the next login on, and the trial begins.
    fn finish(&self, outcome: &Outcome, cfg: Config, when: When) {
        let mut problem = outcome.problem.clone();
        let mut works = !outcome.ups.is_empty();
        let partly = works && !problem.is_empty();
        let limit = setup::charge_after(&cfg, when);
        if works {
            if partly {
                problem = setup::partly_note(when, &problem);
            }
            let saved = self
                .ui
                .adopt(cfg)
                .and_then(|()| config::set_autostart(true).map_err(|e| tf("settings.save_failed", &[&e])));
            if let Err(e) = saved {
                (works, problem) = (false, e);
            }
        }
        let (icon, title, what) = &self.end;
        let (name, class, text) = match (works, partly) {
            (true, false) => ("object-select-symbolic", "success", t("setup.ready")),
            (true, true) => ("dialog-warning-symbolic", "warning", t("setup.partly")),
            (false, _) => ("dialog-error-symbolic", "error", t("setup.failed")),
        };
        icon.set_icon_name(Some(name));
        icon.set_css_classes(&[class]);
        title.set_label(text);
        what.set_label(&problem);
        what.set_visible(!problem.is_empty());
        self.state.set_visible(false);
        self.trial.0.set_visible(false);
        self.trial.1.set_label(Proof::note(self.there.is_active()));
        self.proof.set((Proof::default(), limit));
        self.show(if works { Step::Ready } else { Step::Failed });
    }

    /// Takes a reading into the trial.
    pub fn observe(&self, view: &View) {
        if self.step.get() != Step::Ready {
            return;
        }
        let (before, limit) = self.proof.get();
        let proof = before.next(view.level, view.charge, limit);
        self.proof.set((proof, limit));
        let state = if view.charge_text.is_empty() {
            view.status.clone()
        } else {
            format!("{} · {}", view.status, view.charge_text)
        };
        self.state.set_label(&state);
        self.state.set_visible(true);
        self.show_proof(proof);
        let (trial, first, _) = &self.trial;
        if !trial.is_visible() {
            trial.set_visible(true);
            self.voice
                .say(&self.page, &[&state, t("setup.proof"), &first.label(), proof.text()]);
        } else if proof != before {
            self.voice.say(&self.page, &[proof.text()]);
        }
    }

    /// Takes a reading that did not come into the trial.
    pub fn unheard(&self) {
        if self.step.get() != Step::Ready {
            return;
        }
        let (before, limit) = self.proof.get();
        let proof = before.unheard(self.there.is_active());
        if proof != before {
            self.proof.set((proof, limit));
            self.state.set_visible(false);
            self.show_proof(proof);
            self.voice.say(&self.page, &[proof.text()]);
        }
    }

    /// Shows where the trial is: what to check first, and what to do now.
    fn show_proof(&self, proof: Proof) {
        let (_, first, now) = &self.trial;
        first.set_visible(proof != Proof::Done);
        now.set_label(proof.text());
        for class in ["success", "warning"] {
            now.remove_css_class(class);
        }
        match proof {
            Proof::Done => now.add_css_class("success"),
            Proof::Out | Proof::Deaf => now.add_css_class("warning"),
            Proof::Charging | Proof::Ready => {}
        }
    }
}
