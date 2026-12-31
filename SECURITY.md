# Security

> [!WARNING]
> ups-gui is a work in progress: it has not been audited and comes with no warranty. Do not let it be the only thing between a blackout and data you cannot afford to lose.

## Reporting a vulnerability

Please do not open a public issue for a vulnerability. Report it privately on GitHub: **Security → Report a vulnerability** in this repository, or directly at <https://github.com/anto294/ups-gui/security/advisories/new>.

Say which version, what you did and what happened. The maintainer aims to answer a report within 7 days. A confirmed flaw is fixed in the next release, which names it in the [changelog](CHANGELOG.md), and you are credited there unless you prefer not to be. Please keep it private until that release is out, or for 90 days at most.

Only the latest release gets fixes.

## How ups-gui is protected

- **No privileges.** The tray icon and the windows run as the user. The packages install no setuid program, and their one service, which has NUT sleep with the computer, is off until you or the guided setup turn it on; those of Debian, Ubuntu and Arch Linux delete the one ups-gui up to 0.5.1 wrote in `/etc/systemd/system`, if it is still word for word as it was. Two things run as root, only when you ask for them and after the system has had the password of an administrator, each time: the guided setup of NUT, and its repair.
- **The guided setup takes no text.** `ups-gui --setup-nut` accepts the USB ids of a UPS NUT knows, a charge from 5 to 95 or the word `low`, and a language, and refuses anything else: no path, name or command of the user who asks reaches a file or a program of root. It writes only the files of NUT and a copy of them in `/var/lib/ups-gui` for the repair, with one more where SELinux keeps NUT out of its own folder (`/etc/tmpfiles.d/ups-gui-nut.conf`, which has systemd make the one it is let use: SELinux itself is not touched), and turns on one service of systemd, which comes with the packages, stops the drivers of NUT and `upsmon` while the computer sleeps and starts again those that ran; where no package has brought it, it writes that service too. It keeps a copy of each file of NUT, and puts them back when the UPS does not answer. The polkit action it comes with (`io.github.anto294.ups-gui.setup-nut`) covers that option alone and never spares the password.
- **The repair takes no text at all.** `ups-gui --repair-nut` accepts a language and nothing else. It copies files between the folder of NUT and `/var/lib/ups-gui`, whose copies are for root alone since `upsd.users` has passwords, and starts the services of NUT; the name of the UPS it waits for, which it reads from that copy, is refused unless it is letters, digits, dots, dashes and underscores. Its polkit action (`io.github.anto294.ups-gui.repair-nut`) covers that option alone and never spares the password.
- **It only reads the UPS.** Of `upsd` it asks the list of the UPSes and their variables, without logging in. It sends no command to a UPS, changes no variable, and asks for no password.
- **One connection.** The only address ups-gui connects to is that of the `upsd` in its settings, this computer by default. It sends nothing anywhere else, and does not look for updates.
- **The report for a problem is sent by you alone.** ups-gui writes it to a file and opens the page of the issues; it sends nothing. The names of the user and of the computer, serial numbers, passwords and network addresses are taken out of it, and the window shows the whole of it first.
- **The answers of the server are not trusted.** It may be any computer of the network: lines, rows and the time of a reading are bounded, bytes that are not text are replaced, what it sends is shown as text and never as markup, and the reader of the protocol is fuzzed on every change (`fuzz/`).
- **The shutdown is off unless chosen**, and asked of the system (logind) with the rights of the user: where the system wants a password, it does not happen. It comes only with the UPS on battery, after a notice that can be stopped.
- **Requests between its own programs.** The window and the tray icon talk over Unix sockets only their user can open (mode 0600, from the first instant: where the session has no folder of its own, the socket is made in a private one and only then moved to its place), with a fixed list of requests, none of which turns the computer off. One ends the icon, and with it the shutdown it would do: the window sends it only once the user has said yes. One stops a countdown to the shutdown, as the button of its notice does, and one has the settings read again: the panel of Plasma sends them.
- **The panel of Plasma only runs ups-gui.** `ups-gui --status` prints what it shows, a file of the session folder only its user can open; other commands of ups-gui open the window, stop a shutdown, and turn the notifications and the power saver on or off, which are the only settings it changes. Plasma shows it only while `ups-gui` holds its name on the bus of the session.
- **The setup of `upsmon` is yours to read.** Outside the guided setup, `ups-gui --upsmon-setup` writes a script on the terminal; you read it and run it. The name of the UPS, the only value of the server in it, is refused unless it is letters, digits, dots, dashes and underscores. The script keeps a copy of the files it changes and makes a random password for `upsmon`.
- **Code.** `unsafe` is denied but in two places: the lock of the single instance, and the code cxx-qt generates for the window of KDE.
- **Supply chain.** Every GitHub Action is pinned to a full commit; CodeQL, OpenSSF Scorecard, a dependency review on every pull request, `cargo-deny` (advisories, licenses, sources: crates.io only) on every change and a daily audit of the crates. The packages of a release are built in GitHub Actions, with SHA256SUMS and a signed build provenance: `gh attestation verify <file> --repo anto294/ups-gui`. The [package repository](https://packages.drsprojects.app) gives out those same files, once it has checked their provenance, and signs its lists with [a key of its own](https://packages.drsprojects.app/#key).

## What it does not protect from

- **A server you do not trust.** The protocol of NUT is read in clear and the server is not authenticated. Who runs that `upsd`, or can change what travels between it and you, can say there is a blackout with the battery empty: with the shutdown chosen, the computer shuts down. Use a server on a network you trust, or a tunnel.
- **Another program of the same user.** It can do all that ups-gui can.
