# Changelog

All notable changes are recorded here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [Unreleased]

## [0.6.1] - 2027-01-01

Where ups-gui is the one that turns the computer off, the notice of it, with the button that stops it, could stay out of sight: it now comes up on screen. And the power that goes away all at once no longer takes the history of the blackouts with it, nor the settings just saved. There is nothing to press after this update. If ups-gui says that the settings cannot be read, such a power cut had emptied them: open its settings and choose them again, the shutdown first.

### Changed

- The notifications say in their title what happened, such as "The power is out", and the rest below. The title was the name of ups-gui, which the desktop shows already, and in its list GNOME cut the text after a few words.
- A click on the notification of a blackout closes it as it opens the window. On GNOME it stayed in front of the window.
- That the battery of the UPS is to be replaced is told again once a blackout is over, and not only when ups-gui starts.

### Fixed

- The notice that the computer is about to shut down, with the button that stops it, could stay out of sight: on KDE Plasma where the notice of the blackout had been put aside with its arrow, on GNOME with the window of ups-gui in front. The computer then turned off without a word, where ups-gui was the one to do it. Every notification about the power now comes up on screen.
- The power that went away all at once in a blackout, as it does with a battery at its end, could leave the history of the blackouts empty, those of before too. On a disk with the XFS file system the settings saved in the half a minute before were lost with it, the shutdown among them. What ups-gui saves is now on the disk before it takes the place of what was there.
- The same could undo what the guided setup and "Repair NUT" had just said to be done, for who pulled the plug at once to try it. They now say so when the disk has it all.
- A settings file with nothing in it was taken for the default settings, which never shut the computer down, and nothing said so. ups-gui now says that the settings cannot be read.
- A computer that went off in a blackout, and was on again within ten minutes, was taken for one that had stayed on. The history gave the blackout more time than the battery had held, and the next one could then say that the battery was to be replaced.
- GNOME shows one notification at a time. With the power gone again, the one on screen could still say that it was back, and one about a battery to be replaced could hide that of a blackout until it was closed. Each one about the power now closes the ones before.
- A desktop slow to show its first notification, as at login, made ups-gui lose track of it: on GNOME it stayed there and hid all the others. The readings of the UPS, and the shutdown, no longer wait for the desktop either.
- On GNOME the icon went away at each update of ups-gui, until the next login, with ups-gui still at work. It stays in its place.
- On Cinnamon, and in the bar of every Linux Mint, a click on the icon did nothing. It now opens the window, and the right button opens the menu. It is the same on Xfce and on every other desktop but KDE Plasma and GNOME, where a click opens the menu as before.
- On Cinnamon, the desktop of Linux Mint, and on others whose panel is dark with a light theme, the icon had a dark outline: only the fill of the battery was to be seen.
- On Wayland the window of ups-gui, open behind others, did not come forward when it was asked for from the menu of the icon, the panel of KDE Plasma or a notification: GNOME said that it was ready, and KDE Plasma coloured it among the open windows. It comes forward.
- On openSUSE and Arch Linux the guided setup failed at once where something else was installing, as the updates of the desktop in the background often are. It waits for up to two minutes, as it did on Debian and Ubuntu already.
- During the first guided setup a notification said that the communication with the UPS was lost, and another that it was restored, of a UPS not yet set up.
- On Xfce and LXQt a notification of ups-gui had two buttons alike.
- A percent sign could end up on the line after its number.

### Security

- The library ups-gui talks to the desktop with (zbus) is the one without a flaw that could lock up the icon, until it was started again, when the desktop asked about it at the wrong moment (RUSTSEC-2026-0752).

## [0.6.0] - 2026-12-31

ups-gui comes to Fedora and openSUSE, and no longer takes a computer for protected where NUT runs but does not watch the UPS: look at the overview after this update, and if it warns, run the guided setup again or press "Repair NUT". The way from the guided setup to a computer that turns itself off in a blackout was gone through in virtual machines of nine systems.

### Added

- Packages for Fedora 44 and 45, openSUSE Leap 16.0 and 16.1 and Tumbleweed, for x86_64 and aarch64. There `dnf install ups-gui` and `zypper install ups-gui` bring the window made for the desktop that is there, and on KDE Plasma the panel too.
- The guided setup installs NUT and sets it up on openSUSE too. The files of NUT there come with a UPS that does not exist, as an example: where no one has changed it, it is taken out of them. With SELinux at work, as it is there by default since Leap 16, no driver of NUT may use the folder it comes with, and NUT does not start: the setup leads it to one that SELinux knows.
- The report for a problem says whether SELinux is at work.

### Fixed

- The windows took this computer for protected wherever `upsmon` ran. One with a wrong password, or that watches the UPS of a NAS, never shuts it down for the UPS plugged in here: ups-gui now asks `upsd` who is logged in to the UPS, and warns. "Repair NUT" waits for `upsmon` to be at work too, before it says that all is in order.
- The window for GNOME cut its warnings after three lines, before what there is to do. It shows them whole.
- On Fedora the guided setup asks for `nut-client` by its name: `upsmon` is in it, and `nut` only recommends it.
- The guided setup, and the script of `--upsmon-setup`, took a UPS of another computer for the one here where both have the same name, as with a NAS that calls its own `ups`: half a minute later they ended with a message that explained nothing. They now say which UPS `upsmon` watches already, and leave that as it is.
- Where the guided setup is told to leave the computer on, `upsmon` is turned off also when it has nothing to watch: on many systems it comes turned on, and it failed at each start of the computer.
- The guided setup said now and then that `upsmon` "did not stop" just as it was stopping.

## [0.5.3] - 2026-12-30

Installing ups-gui is easier: a package repository that also brings the next versions, and the window made for the desktop. Who has it already has nothing to do after this update.

### Added

- ups-gui can be installed from a package repository, which keeps it up to date with the rest of the system, on Debian 13, Ubuntu 24.04 and 26.04, and Arch Linux: [how](https://github.com/anto294/ups-gui#install). Who installed it from the files of a release can add the repository at any time, and has the next version from there.

### Fixed

- `apt install ups-gui` brought the window of KDE Plasma to every desktop. It now brings that of GNOME, the desktop of Debian and Ubuntu; for KDE Plasma ask for `ups-gui-kde` and `ups-gui-plasma`, which come without it.
- With no window installed, ups-gui names first the package that has the one made for the desktop in use, and says so in a notification each time it is opened. With the icon there already it said so only on the terminal, which who opens it from the applications does not see.

## [0.5.2] - 2026-12-29

There is nothing to press after this update, also for who did not press "Repair NUT" after the one to 0.5.1: the service that has NUT sleep with the computer now comes with the packages.

### Changed

- The service that has NUT sleep with the computer comes with the packages, turned off, and the guided setup turns it on. An update brings a new one by itself: before, "Repair NUT" had to be pressed for it. Who set NUT up by hand can turn it on too, with `sudo systemctl enable ups-gui-nut-sleep.service`. Removing the packages takes it away.
- The update to this version deletes the service that the guided setup wrote in `/etc/systemd/system`, which would hide the one of the packages; it stays on if it was. One changed by hand is left there.

### Fixed

- The guided setup failed on Ubuntu 26.04 where NUT was not installed yet: "Installing NUT…" took more than three minutes, and at the last step NUT was left off, with an error of systemd. The packages of NUT start its services before they have any settings, and there they get in the way of each other. They are now held back until the settings are written.
- The guided setup and "Repair NUT" failed when they came right after NUT had failed to start a few times in a row, since systemd then refuses to start it for ten seconds.

## [0.5.1] - 2026-12-29

Who set NUT up with the guided setup should press "Repair NUT" in the settings once after the update or, where that button is not there, run the guided setup again: the computer then goes to sleep at once again, and NUT does not shut it down by mistake as it wakes up in a blackout.

### Added

- The report for a problem says whether NUT sleeps with the computer and whether there is a copy for "Repair NUT", with the messages of the service that has it sleep.
- For a UPS plugged into another computer or a NAS, the guided setup says that the router or the switch between the two needs its power from the UPS too, and its trial tells when that is what is missing. Without it a computer that is set up right hears nothing of a blackout, and does not shut down.

### Changed

- Why a NUT server cannot be reached is told in plain words, in the language of the session: "no NUT server answers there" in place of "Connection refused (os error 111)".

### Fixed

- "Do not shut down", pressed while ups-gui waited for an answer of a NUT server gone silent, came too late when the countdown ended meanwhile: the computer shut down all the same, and a notification said that it stayed on. What was asked during a reading now comes first.
- A shutdown stopped with the battery almost empty, or after the order of NUT, says what may still turn the computer off: it said "unless the battery is almost empty". It stays on screen until the power is back, as the notification of the blackout it takes the place of.
- A UPS lost in the middle of a blackout, as with a NAS that goes off first, leaves a notice on screen that says to save the work, until it is heard again or the power is back. The one that came went away by itself, and took that of the blackout with it.
- A computer put to sleep in a blackout, with `upsmon` set up by ups-gui, could shut down as it woke up, with NUT 2.8.1, that of Debian 13 and of Ubuntu 24.04. `upsmon` now sleeps with the computer, as the driver of the UPS does. Who has the service for the suspend already gets the new one from "Repair NUT", or from the guided setup.
- The computer goes to sleep at once again. Since 0.4.0 it waited for the driver of the UPS to end, which takes some of them six seconds.
- A setting switched in the panel of Plasma, or by a command, with the window open, and then switched back in the settings of the window, was not saved. The guided setup too keeps what was switched there meanwhile.
- The details of a UPS that no longer answers say that they are its last values: they stood there as if they were of now.
- On KDE, why the settings could not be saved is said over the page, in sight wherever it is scrolled to, and by a screen reader: it was at the top of the page, with the button at its foot.
- A UPS that calibrates itself, on its battery with the power there, is no longer said to have lost the power, by a notification and in the easy interface, nor kept among the blackouts. The shutdown and the power saver told the two apart already.
- On KDE the guided setup opened again starts from where the UPS is, also for one of another computer or a NAS, as on GNOME.
- After a suspend the communication with the UPS is not said to be lost, and then back, while its driver starts again.
- A switch of the panel of Plasma goes back where it was when the setting cannot be saved.
- A charge the driver gives as "nan" is one it does not know, and no more "0 %".
- On GNOME the page of the graphs, with no readings yet, has an icon that is there.
- `ups-gui --status` fails when the icon does not run, also where the icon was killed: it went on printing its last state.
- The guided setup works also for who gives new files stricter rights than usual (a umask of 077): NUT could not read those written for it.
- A screen reader says how "Repair NUT" goes and how it ended. Its dialog on KDE stays until the end, and the window shows at once a UPS that is back.
- "Repair NUT" that finds no UPS says what to do with a new one: the guided setup.
- "Repair NUT" pressed twice lost the files of NUT as they were before the first time. The copy of them stays now, until they change again.
- "Repair NUT" turned the shutdown back on for who had told the guided setup to leave the computer on. It turns on only one that was asked for.

### Security

- The report for a problem leaves out the name of the NUT server also where the settings cannot be read: it gave their file as it was.
- The window of KDE shows what the server sends as it is. It read a tag in the name of the UPS or in one of its values as markup: a server made to, or one taken over, could have it fetch a picture from an address of its choice, and so tell it that the window was open. The tooltip of the icon has no tag in it either.
- The library ups-gui talks to the desktop with (zbus) is the one without a flaw that let a program of the same bus cut the icon off it with one odd message (RUSTSEC-2026-0724). To build ups-gui takes Rust 1.87 now.

## [0.5.0] - 2026-12-18

Who set NUT up with the guided setup should run it once more after the update: it then keeps the copy of the files of NUT that "Repair NUT" puts back.

### Added

- "Repair NUT", for when NUT of this computer worked once and no longer does, as after its files were changed by hand: it puts NUT back as the guided setup last saw it work, after saying that changes made by hand are replaced and where the files of now are kept. The window offers it where a reading fails, and in the settings. `ups-gui --repair-nut` does the same from a terminal. The guided setup keeps the copy it puts back from now on: who set NUT up with it before runs it once more to have one.

### Changed

- The icon waits with a few threads, where it had one for each core of the computer besides: 9 in place of 16 on one of twelve cores, and a little less memory.
- The panel of Plasma takes the state apart only when it has changed, not every two seconds.

## [0.4.0] - 2026-12-18

Who set NUT up with the guided setup should run it once more after the update: the driver of the UPS then sleeps with the computer, and the UPS is read again after a suspend.

### Added

- "Quit" is back, in the menu of the window, where it is not pressed by mistake: it asks first, then ends the icon and the window.
- The interface speaks German, French, Spanish and Brazilian Portuguese too, written as by those who speak it.
- On KDE Plasma a panel of the system tray, in the new package `ups-gui-plasma`, takes the place of the icon and of its menu, made like those of the battery and of the network: the icon of the settings, coloured or the desktop's own battery, then a click for the state, a bar for the charge and one for the power the devices draw, the runtime and the other values, switches for the power saver in a blackout and for the notifications, a button that opens the window and, during a countdown to the shutdown, one that stops it. "Configure UPS Monitor…" in its menu opens the settings.
- `ups-gui --status`, which prints what that panel shows; `ups-gui --stop`, which stops a countdown to the shutdown; `--notify=on|off` and `--save-power=on|off`, which turn those settings on or off.

### Fixed

- After a suspend the UPS is read again. Many drivers of NUT lose it while the computer sleeps, and only tell that their data are stale: the guided setup now has systemd stop the driver before the computer sleeps and start it again when it wakes up. Where it happens, the window says it and offers the guided setup, which who set NUT up with it before should run once more.
- On KDE the long text of a checkbox or of a choice goes on a new line, where before it ran past the edge of a narrow window.

### Security

- The icon and the window take requests only from programs of the same user, also where the session has no folder of its own and the temporary one stands in: there the socket was open to all for an instant.

## [0.3.0] - 2026-12-17

Who had the guided setup leave the moment of the shutdown to the UPS (FSD), with 0.1.2 or 0.2.0, should run it once more after the update, for the net below.

### Added

- A net under the shutdown at the word of the UPS (FSD), which some UPSes say late or never: the guided setup has ups-gui shut the computer down at 15 % of charge, or at 25 % where the charge is a guess, if the word has not come by then. It works while the icon runs. The window says both.
- After an update the icon starts again by itself with the new version, once the power is there and no shutdown is under way. Until now it went on with the old one until the next login.

## [0.2.0] - 2026-12-17

### Added

- In a blackout the computer saves power, so that the battery of the UPS lasts longer: ups-gui has the system hold its power saver profile until the power is back, then the profile is the one of before. It needs power-profiles-daemon or the TuneD equivalent, which KDE Plasma and GNOME use too. A profile chosen by hand during the blackout wins. It is on from the start, and the settings turn it off.
- A minimal look for the tray icon, beside the coloured one: on KDE Plasma and GNOME it is the desktop's own battery icon, as on a laptop. The choice is in the settings of the easy interface too.

### Changed

- The panel of the icon opens the settings, and has no "Quit" any more, as the icons of the system have none: pressed by mistake, it left the computer with no notice of a blackout. The start at login is in the settings, and `pkill -x ups-gui` ends the icon.

## [0.1.2] - 2026-12-17

### Added

- The guided setup can shut the computer down when the UPS says its battery is almost empty, which is when NUT gives its order (FSD), in place of a charge. How long is left then is up to the UPS, and some say it late or never: a charge stays the choice offered first.

### Changed

- `ups-gui --upsmon-setup`, with `shutdown = "fsd"` in the settings, has `upsmon` go by what the UPS says of its battery. It took the charge of the settings, which was not the choice made.
- The window says that the computer shuts down when the battery is almost empty, where that is what NUT goes by. It said only "Active".

## [0.1.1] - 2026-12-17

Who chose to leave the computer on, in a guided setup run again with 0.1.0, should run it once more after the update: NUT may still shut the computer down.

### Added

- The guided setup can shut the computer down after a time without power too, which is easier to tell than a charge, and surer where the UPS only estimates it. ups-gui counts the time, and NUT still shuts down at a charge if the battery gets there first or no one is logged in.

### Changed

- The settings say when NUT shuts this computer down, and at which charge: after the guided setup they said "Never". The easy interface shows only when the computer shuts down, with a button that asks the question of the guided setup again.
- The guided setup, run again, starts from the charge chosen before.

### Fixed

- The guided setup, run again to leave the computer on, takes the shutdown away from NUT. It said so, and NUT went on shutting the computer down at the charge chosen before.
- On KDE, a choice of the guided setup made through a screen reader is taken. Two were shown as chosen, and the old one stood.

## [0.1.0] - 2026-12-17

The first release.

### Added

- A system tray icon (StatusNotifierItem) for a UPS managed by NUT: a battery whose fill is the charge and whose colour is the state, with a bolt beside it while it charges, in a light, a dark and a contrast style chosen by the desktop theme or in the settings.
- A click on the icon opens a panel the desktop draws: model, state, charge, estimated runtime, time to a full charge, load and voltages.
- Notifications when mains power is lost or restored, when the battery is almost empty, when the UPS goes in bypass or off and protects nothing, and when communication with the UPS is lost or restored.
- A notification when, on battery, the runtime left falls under a number of minutes chosen in the settings (5 unless changed, 0 for never).
- A notification when the UPS says its battery is to be replaced, and when it has too much load.
- The notification of a blackout stays on screen until the power is back, when the one of its end takes its place. A click on a notification, or on its "Open" button, opens the window.
- A Kirigami window, in the style of the desktop on KDE Plasma, with an overview, every NUT variable with a search, the settings, and a page about the application. It is a program of its own, `ups-gui-kde`, that the tray icon starts: the icon carries no toolkit.
- A libadwaita window, `ups-gui-gnome`, with the same pages in the style of GNOME, for GNOME and the other GTK desktops. The icon starts the window of the desktop in use.
- An easy interface, the default, with the essentials in plain words, and an advanced one with every value and every setting.
- A history of the blackouts seen while the tray icon runs: when each started, how long it lasted and how far down the battery came. From blackouts at about the same load it tells whether the battery holds as it did, and a battery that got weaker is notified.
- Graphs of the charge, the load and the input voltage over the last hour, six hours or day, in the advanced interface. The tray icon keeps a reading about once a minute, and every ten seconds on battery. The pointer, or the arrow keys, go over the readings; a screen reader tells the last, the lowest and the highest.
- The shutdown of this computer in a blackout, off unless chosen in the settings: at a charge of the battery, at a runtime left, after a time on battery, or when NUT orders it. The computer shuts down, or hibernates. A notice with a countdown comes first; its button, or the panel of the icon, stops it, and the power back calls it off. Choosing it turns the start at login on, since the icon does it. A button tries it all but the turning off, and says what would have happened.
- `ups-gui --upsmon-setup` writes a script that sets `upsmon`, the service of NUT, up to shut this computer down at the limit of the settings with no one logged in too. The advanced settings have the command to copy.
- The window says whether this computer will shut down by itself when the battery runs out, by NUT's `upsmon` or by ups-gui, and at which limit, and warns when nothing will, or when something would get in the way.
- A guided setup, for who has just bought a UPS: it finds the one plugged in by USB, asks when to shut down, says what is going to happen, installs and configures NUT once the system has had the password, and ends with a trial in which the plug is pulled for a moment. For a UPS of another computer or of a NAS it asks for the address. It opens by itself at the first start, and is in the settings afterwards. `ups-gui --setup-nut` does the same from a terminal.
- "Report a problem", in the menu of the window, writes one text file with what it takes to find out why something does not work, without names, serial numbers, passwords and addresses, and opens the page of the issues. `ups-gui --report` writes the same in a terminal.
- When a reading fails, the window says what is missing and the steps that put it right, with a button to the settings: NUT not installed, `upsd` not running or not listening, a server that does not answer, no UPS in `upsd`, a UPS of another name, a driver that does not answer.
- Settings that cannot be read are told, in a notification and in the window, and the icon goes on with the last ones it read: a broken file does not turn the shutdown off in silence. Saving again keeps the broken file aside.
- Two modes: standalone, with NUT on this computer, or client of a NUT server on the network.
- A built-in table of 1818 UPS models from Network UPS Tools. It names a UPS that does not name itself, gives its nominal power, so that the load is shown in W or VA, and estimates the runtime of a UPS that reports none. What the UPS did not report is marked with ≈, and so are a charge and a runtime that the NUT driver estimates by itself.
- The estimated time to a full charge, when the driver knows the time of a full recharge (`chargetime` in `ups.conf`).
- Both windows work with the keyboard alone and tell a screen reader every value and every setting by its name, and each step of the guided setup as it comes.
- English and Italian, by the language of the session.
- Start at login, from the settings.
- Packages for Debian 13, Ubuntu 26.04 and Arch Linux: the tray icon, and one for each window. For Ubuntu 24.04 the icon and the window of GNOME: it has no Kirigami for Qt 6.
- A manual page, `man ups-gui`, for the icon and the two windows.
