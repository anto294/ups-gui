# ups-gui

[![License: GPL v3+](https://img.shields.io/github/license/anto294/ups-gui?color=blue)](LICENSE)
[![Platform: Linux](https://img.shields.io/badge/platform-Linux-informational?logo=linux&logoColor=white)](#requirements)
[![Status: work in progress](https://img.shields.io/badge/status-work%20in%20progress-yellow)](#status)
[![CI](https://github.com/anto294/ups-gui/actions/workflows/ci.yml/badge.svg)](https://github.com/anto294/ups-gui/actions/workflows/ci.yml)
[![Packages](https://github.com/anto294/ups-gui/actions/workflows/packages.yml/badge.svg)](https://github.com/anto294/ups-gui/actions/workflows/packages.yml)
[![CodeQL](https://github.com/anto294/ups-gui/actions/workflows/codeql.yml/badge.svg)](https://github.com/anto294/ups-gui/actions/workflows/codeql.yml)
[![OpenSSF Scorecard](https://img.shields.io/ossf-scorecard/github.com/anto294/ups-gui?label=openssf%20scorecard)](https://scorecard.dev/viewer/?uri=github.com/anto294/ups-gui)
[![GitHub stars](https://img.shields.io/github/stars/anto294/ups-gui?style=social)](https://github.com/anto294/ups-gui/stargazers)

A monitor for a UPS managed by [Network UPS Tools](https://networkupstools.org) (NUT) on a Linux desktop: an icon in the system tray, notifications when the power goes and comes back, a window with every value the UPS reports and, if you ask for it, the shutdown of the computer in a blackout.

ups-gui never commands the UPS. Shutting the computer down when the battery runs out is the work of NUT's own `upsmon`; where that is not set up, ups-gui can do it, at a limit you choose or on NUT's order: see [Shutdown in a blackout](#shutdown-in-a-blackout).

To install it on Debian, Ubuntu, Fedora, openSUSE or Arch Linux, see [Install](#install). At the first start a [guided setup](#guided-setup) finds a UPS plugged in by USB and sets NUT up for it.

<p align="center">
  <img src="img/screenshots/plasma-panel.png" width="44%" alt="The panel in the system tray of KDE Plasma: everything is fine, the battery is at 96 % and would last 25 minutes, the power the devices use, and switches for the power saver in a blackout and for the notifications">
  <img src="img/screenshots/kde-overview.png" width="48%" alt="The overview on KDE Plasma, in the advanced interface: the UPS is on line and charging, at 96 %, with its load, runtime and voltages, and shuts the computer down at 30 % of charge">
</p>

<table>
  <tr>
    <td width="50%"><img src="img/screenshots/kde-easy.png" alt="The easy interface: everything is fine, the charge of the battery, the time on battery and the automatic shutdown"><br><sub><b>The easy interface</b>: the essentials, in plain words.</sub></td>
    <td width="50%"><img src="img/screenshots/kde-history.png" alt="The history of the blackouts: when each started, how long it lasted, how far down the battery came"><br><sub><b>The blackouts</b>: when, for how long, how far down the battery came.</sub></td>
  </tr>
  <tr>
    <td><img src="img/screenshots/kde-graphs.png" alt="The graphs of the charge, the load and the input voltage over the last hour, with a blackout in it"><br><sub><b>The graphs</b> of the charge, the load and the input voltage.</sub></td>
    <td><img src="img/screenshots/kde-settings.png" alt="The settings of the easy interface: the guided setup and the repair of NUT, the interface, the mode, when the computer shuts down, the icon, the notifications, the power saver and the start at login"><br><sub><b>The settings</b>, with the guided setup, the repair of NUT and the shutdown in a blackout.</sub></td>
  </tr>
  <tr>
    <td><img src="img/screenshots/gnome-overview.png" alt="The same overview in the window for GNOME, with the dark style"><br><sub><b>The window for GNOME</b>, the same values in the style of its desktop.</sub></td>
    <td><img src="img/screenshots/kde-setup.png" alt="The guided setup: where the UPS is plugged in, into this computer, where one was found, or into another computer or a NAS"><br><sub><b>The guided setup</b>, from the cable to a computer that shuts down by itself.</sub></td>
  </tr>
</table>

## Status

Early: the first releases are out. It is developed and tried on KDE Plasma (Wayland) with a PowerWalker on the `nutdrv_qx` driver. The window has been tried on GNOME too (Debian 13), and the guided setup with that UPS on Debian 13 and on Arch Linux. With a made-up UPS, in virtual machines of Debian, Ubuntu, Fedora, openSUSE and Arch Linux, it has been taken from the guided setup through a restart and a suspend to the end of a blackout, where the computer turns itself off. On the desktop of Ubuntu 26.04 it was also gone through by hand, from the menu of the applications to the notices of a blackout, with its GNOME and with KDE Plasma 6.6. The icon, the window and the notices were looked at on Cinnamon, Xfce, LXQt and MATE too. The tray icon needs a desktop with StatusNotifierItem: KDE Plasma has it, GNOME needs the AppIndicator extension, which Ubuntu comes with. Without a tray the notifications still arrive, and the window opens from the applications of the desktop.

## What it does

- **Guided setup.** For who has just bought a UPS: it finds the one plugged in by USB, asks when to shut down, says what it is going to do, sets NUT up once the system has had the password, and ends with a trial in which the plug is pulled for a moment. No terminal and no file to edit. It opens by itself at the first start, and is in the settings afterwards: see [Guided setup](#guided-setup).
- **Tray icon.** A battery whose fill is the charge and whose colour is the state: green on line, orange on battery, red when the battery is almost empty, an exclamation mark when the UPS is in bypass or off and protects nothing, barred when the UPS cannot be reached. A bolt is beside the battery while it charges; for a UPS that does not say when it does, that is on mains power with the charge below 95 %. Its outline suits the desktop theme, or is chosen in the settings. There is a minimal look too: on KDE Plasma and GNOME it is the desktop's own battery icon, the one a laptop has in the same panel, with its bolt while there is power; elsewhere the same drawing in one colour, orange and red left for what asks for attention.
- **Panel.** A click on the icon opens a menu the desktop draws in its own theme: model, state, charge, estimated runtime, time to a full charge, load, voltages. From it the window opens, on the overview or on the settings. On Cinnamon, Xfce and the other desktops beside KDE Plasma and GNOME the menu is of the right button, and a click opens the window.
- **Panel of Plasma.** On KDE Plasma, with `ups-gui-plasma` installed, the icon is a panel of the system tray like those of the battery and of the network, in place of the menu: the icon of the settings, coloured or the desktop's own battery, then a click for the state, a bar for the charge and one for the power the devices draw, the runtime and the other values, switches for the power saver in a blackout and for the notifications, a button that opens the window and, while a shutdown counts down, one that stops it. "Configure UPS Monitor…" in its menu opens the settings. Plasma shows it while `ups-gui` runs.
- **Notifications.** Mains power lost, little runtime left, battery almost empty, mains power restored, the UPS in bypass or off, its battery to replace, too much load, communication with the UPS lost and restored. The notification of a blackout stays on screen until the power is back or until you close it. A click on a notification opens the window.
- **Window.** An overview, the list of every NUT variable with a search, the history of the blackouts, the graphs, the settings, and a page about the application. It is a program of its own, one per family of desktops, so that each has the look of its desktop and none carries the toolkit of another. `ups-gui-kde` is a Kirigami window: on KDE Plasma it has the style, colours, fonts and icons of the desktop. `ups-gui-gnome` is a libadwaita window, for GNOME and the other GTK desktops; its preferences take effect as they are changed, as GNOME's do.
- **History.** The blackouts seen while the tray icon runs: when the power went, for how long, and how far down the battery came. A blackout the computer did not see the end of, because it went off first, is told as such. A UPS that calibrates itself, on its battery with the power there, is no blackout.
- **Battery health.** From four blackouts at about the same load ups-gui tells whether the battery holds as it did, and notifies one that got weaker. It compares the time each percent of the charge lasted, or, where the charge is only a guess of the driver, the voltage of the battery after a minute. It is a hint from everyday blackouts, not a test of the battery.
- **Graphs.** In the advanced interface, the charge, the load and the input voltage over the last hour, six hours or day, from the readings the tray icon keeps about once a minute, and more often on battery. The pointer over a graph gives the value and the time of a reading, and so do the arrow keys on it.
- **Shutdown in a blackout**, off unless chosen in the settings: at a charge of the battery, at a runtime left, after a time on battery, or when NUT orders it (FSD). The computer shuts down or hibernates. A notice with a countdown comes first, and can be stopped.
- **Power saving in a blackout.** While the UPS is on battery, ups-gui has the system hold its power saver profile, so that the battery lasts longer, and says so in the panel. When the power is back, or if ups-gui ends, the profile is the one of before. A profile chosen by hand during the blackout wins. The settings turn it off.
- **A check on the shutdown.** The window says whether this computer will shut down by itself when the battery runs out, by `upsmon` or by ups-gui, and at which limit, and warns when nothing will, or when something would get in the way. An `upsmon` that runs but is not logged in to this UPS, for a wrong password or because it watches the one of a NAS, counts for nothing.
- **A guide when nothing answers.** At the first start, or when a reading fails, the window says what is missing and the steps that put it right: NUT not installed, `upsd` not running or not listening, a server that does not answer, no UPS in `upsd`, a UPS of another name, a driver that lost its UPS, as after a suspend. Where the guided setup puts it right, its button is there, and the easy interface leaves the commands out.
- **Repair.** Where NUT of this computer worked once and no longer does, as after its files were changed by hand, "Repair NUT" puts it back as the guided setup last saw it work. It says first that changes made by hand are replaced, and where the files of now are kept: see [Repair](#repair).
- **A report for a problem.** "Report a problem", in the menu, shows one text with what it takes to find out why something does not work, to be read, saved and dragged into an issue: see [Reporting a problem](#reporting-a-problem).
- **Easy and advanced.** The easy interface, the default, shows the essentials in plain words: whether the power is there, the battery, and how long it lasts. The advanced one has every value and every setting.
- **Two modes.** Standalone, with NUT on this computer, or client of a NUT server on the network.
- **Models table.** 1818 UPS models from NUT's hardware compatibility list and devices dumps library are built in. A UPS that does not report its own name is told by what it does report (USB ids, driver, firmware family, nominal current and battery voltage). The table also gives the nominal power, so the load is shown in W or VA, and an estimate of the runtime for a UPS that reports none. Every value the UPS did not report itself is marked with ≈.
- **Keyboard and screen readers.** Every page works without a pointer, and a screen reader such as Orca tells each value with its name, and each step of the guided setup as it comes.
- **English, Italian, German, French, Spanish and Brazilian Portuguese**, by the language of the session.

## Install

ups-gui is in the package repository of [DRSProjects](https://packages.drsprojects.app), for Debian 13, Ubuntu 24.04 and 26.04, Fedora 44 and 45, openSUSE Leap 16.0 and 16.1 and Tumbleweed, on x86_64 and ARM (arm64, aarch64), and for Arch Linux on x86_64. Installed from there, it is kept up to date with the rest of the system.

1. Add the repository, once: [its page](https://packages.drsprojects.app/#add) has the few lines to paste in a terminal for each system.
2. Install it. On Fedora and openSUSE the window made for your desktop comes by itself:

   ```sh
   sudo dnf install ups-gui       # Fedora
   sudo zypper install ups-gui    # openSUSE
   ```

   On the others you ask for the window, and the tray icon comes with it:

   | Desktop | Debian, Ubuntu | Arch Linux |
   |---|---|---|
   | GNOME, the one Ubuntu comes with, and any not named here | `sudo apt install ups-gui-gnome` | `sudo pacman -S ups-gui-gnome` |
   | KDE Plasma, the one Kubuntu comes with | `sudo apt install ups-gui-kde ups-gui-plasma` | `sudo pacman -S ups-gui-kde ups-gui-plasma` |
   | LXQt | `sudo apt install ups-gui-kde` | `sudo pacman -S ups-gui-kde` |

3. Open UPS Monitor from the applications. The first time, the [guided setup](#guided-setup) opens by itself.

On Ubuntu 24.04 the window is `ups-gui-gnome` on every desktop: there is no Kirigami for Qt 6 there, which the other needs.

The packages are four, so that no desktop gets the toolkit of another: `ups-gui`, the tray icon and the notifications, the two windows, `ups-gui-kde` and `ups-gui-gnome`, and `ups-gui-plasma`, the panel of KDE Plasma. Plasma loads a panel installed while the session runs at the next start of `ups-gui`: Quit it from the menu of the window and open UPS Monitor again, or log in again.

### Without the repository

The repository is still experimental: a new version gets there within a day, and if it gives you trouble the same packages are files of the [latest release](https://github.com/anto294/ups-gui/releases/latest). Installed from the files, ups-gui is not updated with the system: a new version is to be downloaded and installed by hand. The packages of a system have its name in theirs, such as `ubuntu24.04`, `fc45` for Fedora 45 or `leap16.0`; those of Arch Linux end in `.pkg.tar.zst`.

```sh
# Debian 13 and Ubuntu, with GNOME
sudo apt install ./ups-gui_*.deb ./ups-gui-gnome_*.deb
# Debian 13 and Ubuntu 26.04, with KDE Plasma
sudo apt install ./ups-gui_*.deb ./ups-gui-kde_*.deb ./ups-gui-plasma_*.deb
# Fedora, with GNOME, then with KDE Plasma. On openSUSE: sudo zypper install --allow-unsigned-rpm
sudo dnf install ./ups-gui-[0-9]*.rpm ./ups-gui-gnome-[0-9]*.rpm
sudo dnf install ./ups-gui-[0-9]*.rpm ./ups-gui-kde-[0-9]*.rpm ./ups-gui-plasma-[0-9]*.rpm
# Arch Linux, with GNOME, then with KDE Plasma
sudo pacman -U ups-gui-[0-9]*.pkg.tar.zst ups-gui-gnome-[0-9]*.pkg.tar.zst
sudo pacman -U ups-gui-[0-9]*.pkg.tar.zst ups-gui-kde-[0-9]*.pkg.tar.zst ups-gui-plasma-[0-9]*.pkg.tar.zst
```

## Requirements

- NUT, with the UPS configured, on this computer or on another. The guided setup installs and configures it for a UPS plugged in by USB, on a system with systemd; installing it takes `apt`, `dnf`, `pacman` or `zypper`, and the password is asked by `pkexec`, of polkit. Any other UPS, such as one with a serial cable, is [set up by hand](#a-ups-set-up-by-hand).
- To build: Rust 1.87 or later, which Debian 13 has as `cargo-web`. The window of KDE also needs a C++ compiler, the development files of Qt 6 (Base and Declarative) and one of the `lld` or `mold` linkers; on Debian 13: `apt install build-essential lld qt6-base-dev qt6-declarative-dev qt6-declarative-dev-tools`. The window of GNOME needs the development files of GTK 4 and libadwaita; on Debian 13: `apt install libgtk-4-dev libadwaita-1-dev`.
- To run `ups-gui`, the tray icon and the notifications: D-Bus only. To save power in a blackout, `power-profiles-daemon` or `tuned-ppd`; most desktops come with one.
- To run `ups-gui-kde`: Qt 6 with Qt Quick Controls, KDE's Kirigami and, for the KDE look of the controls, `qqc2-desktop-style`. KDE Plasma 6 has them all. On Debian 13 elsewhere: `apt install qml6-module-org-kde-kirigami qml6-module-org-kde-desktop qml6-module-qtquick-controls qml6-module-qtquick-layouts`.
- To run `ups-gui-gnome`: GTK 4.14 and libadwaita 1.5, or later; GNOME 46 and later have them.

## Build

```sh
cargo build --release
```

The programs are `target/release/ups-gui`, the tray icon, and the two windows, `target/release/ups-gui-kde` and `target/release/ups-gui-gnome`. One window is enough: `cargo build --release -p ups-gui -p ups-gui-kde` builds the icon and the window of KDE, and needs nothing of GTK. The icon looks for the window beside itself, then along `PATH`. By hand, with the window of KDE:

```sh
install -Dm755 target/release/ups-gui target/release/ups-gui-kde -t ~/.local/bin
install -Dm644 packaging/linux/io.github.anto294.ups-gui.desktop -t ~/.local/share/applications
install -Dm644 packaging/linux/io.github.anto294.ups-gui.svg -t ~/.local/share/icons/hicolor/scalable/apps
install -Dm644 packaging/linux/io.github.anto294.ups-gui.metainfo.xml -t ~/.local/share/metainfo
```

To build the Arch Linux packages from source, each release also has its `PKGBUILD`, the one for the AUR, in `ups-gui-<version>-aur.tar.gz`. It builds both windows, so it needs the toolkits of both:

```sh
tar xf ups-gui-*-aur.tar.gz && cd ups-gui && makepkg -s
sudo pacman -U ups-gui-[0-9]*.pkg.tar.zst ups-gui-kde-[0-9]*.pkg.tar.zst ups-gui-plasma-[0-9]*.pkg.tar.zst
```

The packaging is in `packaging/debian`, `packaging/rpm` and `packaging/aur`. `ci/build-deb.sh`, `ci/build-rpm.sh` and `ci/build-arch.sh` build the packages of the last commit in a container of the distribution; `ci/test-package.sh` sees which window comes with them from a repository, installs them in a clean one, with the dependencies they declare and nothing else, sees that the service for the sleep takes the place of those that older versions wrote (`ci/sleep-service/`), and opens every page of the window there; `ci/test-plasma.sh` has Plasma load the panel the same way; `ci/test-setup.sh` runs the guided setup from nothing, where systemd runs and NUT is not there yet, for a made-up UPS on USB. `scripts/vm-build.sh` with `deb`, `ubuntu24.04`, `ubuntu26.04`, `fc44`, `fc45`, `leap16.0`, `leap16.1`, `tumbleweed` or `arch` does it all in the development VM and leaves the packages in `dist/`.

## Use

```
ups-gui            the tray icon, and the window
ups-gui --hidden   the tray icon only (what the start at login runs)
ups-gui --window   the window only
ups-gui --setup-nut 0665:5161 charge=30    set NUT up, as root, see below
ups-gui --repair-nut                       put NUT back as it last worked, as root, see below
ups-gui --upsmon-setup    write the script that sets upsmon up, see below
ups-gui --report          write the report for a problem, see below
ups-gui --status          the state, as the panel of Plasma reads it
ups-gui --stop            stop the countdown to the shutdown, or its trial
ups-gui --notify=off      turn the notifications off, or on; --save-power=on|off the same for the power saver
ups-gui --page=settings   the window on a page: overview, details, history, graphs, settings, setup, report or about
```

`packaging/linux/ups-gui.1` is the manual page.

One tray icon runs per session; starting ups-gui again opens the window. The icon stays until the end of the session, as those of the system do; "Quit", in the menu of the window, ends it before, once asked. After an update it starts again by itself with the new version, but never in a blackout. One window too: asked for again, the one that is open comes forward, or asks for attention on a desktop that lets no window come forward by itself. The window is the one of the desktop in use, when both are installed: that of KDE on KDE Plasma and LXQt, that of GNOME elsewhere. `ups-gui-kde` and `ups-gui-gnome` start one whatever the desktop.

The settings are in the window, and in `~/.config/ups-gui/config.toml`:

| Setting | Default | Meaning |
|---|---|---|
| `host` | `localhost` | The computer `upsd` runs on. |
| `port` | `3493` | The port of `upsd`. |
| `ups` | empty | The UPS to show; empty for the first one `upsd` lists. |
| `interval` | `5` | Seconds between two readings, 1 to 300. |
| `notify` | `true` | Whether power changes are notified. |
| `warn_runtime` | `5` | On battery, the minutes of runtime left under which a warning is notified, up to 120; `0` for never. |
| `save_power` | `true` | Whether the system saves power in a blackout, with its power saver profile. |
| `shutdown` | `never` | When to shut this computer down in a blackout: `never`, `charge`, `runtime`, `time` or `fsd`. |
| `shutdown_charge` | `30` | The charge it is shut down at, in percent, 5 to 95, when `shutdown` is `charge`. |
| `shutdown_runtime` | `5` | The runtime left it is shut down at, in minutes, 1 to 120, when `shutdown` is `runtime`. |
| `shutdown_time` | `10` | The time on battery it is shut down after, in minutes, 1 to 240, when `shutdown` is `time`. |
| `shutdown_action` | `poweroff` | `poweroff`, or `hibernate` to find everything open again. |
| `icon` | `auto` | The tray icon: `auto`, coloured with an outline for the theme; `minimal`, as the battery icons of the system; `light`, `dark` or `contrast`, coloured with that outline. |
| `model` | empty | The model, by its name in the models table; empty to let the table tell it. |
| `advanced` | `false` | The advanced interface; `false` for the easy one. |

### Guided setup

The window asks where the UPS is plugged in and when to shut down, and lists what is going to happen before anything does. For a UPS plugged into this computer by USB, told by its ids from the table NUT has of them (`data/usb.tsv`), it then runs one command as root, which the system asks the password for. It can be run in a terminal too:

```sh
sudo ups-gui --setup-nut 0665:5161 charge=30    # the USB ids of the UPS, as lsusb shows them
sudo ups-gui --setup-nut 0665:5161 low          # the same, at the word of the UPS and not at a charge
```

It:

1. installs NUT, where it is missing, with the program of the distribution, and has its services wait for their settings;
2. adds the UPS to `ups.conf`, unless it is there already, and sets the mode in `nut.conf`. A UPS that is there only for an example, as openSUSE has one, goes. Where SELinux keeps NUT out of the folder its programs talk to one another in, as on openSUSE (`/var/lib/ups`), they are led to `/run/nut`: with `NUT_STATEPATH` in `nut.conf`, and a file of systemd that makes the folder, `/etc/tmpfiles.d/ups-gui-nut.conf`. Each file it changes is kept beside itself as it was before, named `*.before-ups-gui`;
3. starts NUT, now and with the computer, and waits for the UPS to answer. When it does not, the files are put back as they were. When it does, a service of systemd that comes with the packages, `ups-gui-nut-sleep.service`, is turned on: it stops the driver of the UPS and `upsmon` before the computer sleeps, and starts again when it wakes up those that ran. Many drivers lose the UPS on the way otherwise, and only tell that their data are stale; and `upsmon`, where the computer went to sleep in a blackout, may take the silence for an empty battery and shut it down as it wakes up;
4. with a charge given, has `upsmon` shut this computer down at it, with no one logged in too, [as below](#shutdown-with-no-one-logged-in); with `low`, when the UPS says its battery is almost empty. With neither it turns `upsmon` off where ups-gui had set it up, or where it has nothing to watch, and leaves one set up by hand as it is.

To take away what it did, put back the files named `*.before-ups-gui`, turn the service for the sleep off with `sudo systemctl disable ups-gui-nut-sleep.service`, and delete `/etc/tmpfiles.d/ups-gui-nut.conf` if it is there. The copies for the repair are in `/var/lib/ups-gui`, which can be deleted too. Removing the packages of ups-gui leaves NUT as it is set up, but takes that service away: from then on NUT may lose the UPS when the computer sleeps.

Where ups-gui was built by hand, and no package has brought the service, the setup writes it in `/etc/systemd/system`: delete it there once it is off.

With a time on battery chosen in place of a charge, it is ups-gui that shuts the computer down after it, while its icon runs: NUT has no such limit. `upsmon` is set up all the same, at the charge shown, for when no one is logged in or the battery gets there first.

"When the UPS says the battery is almost empty" is the `LB` flag of the UPS, at which `upsmon` gives its order (`FSD`) and shuts down. It does not depend on a charge that may be a guess, but how long is left then is up to the UPS, and some raise it late or never. So ups-gui is a net under it: while its icon runs it shuts down at 15 %, or at 25 % where the charge is a guess, should the word not have come. With no one logged in there is no net: let the battery run down once, with the work saved, before trusting the flag.

For a UPS plugged into another computer, or into a NAS such as those of Synology and QNAP, it asks only for the address, changes nothing there, and has ups-gui do the shutdown: `upsmon` would need a password of that server. The router or the switch between the two has to get its power from the UPS too: without it this computer hears nothing in a blackout, and does not shut down. The trial at the end shows it. A NAS that turns itself off first is no longer heard either: choose a limit this computer gets to before it.

### Repair

At its end, once the UPS answers, the guided setup keeps a copy of the files of NUT that work in `/var/lib/ups-gui/nut-good`, for root alone. When NUT of this computer stops working, after a change by hand, an update or a driver that lost the UPS, the window offers "Repair NUT", which is in the settings too. It says what it is going to do, and runs one command as root once the system has had the password:

```sh
sudo ups-gui --repair-nut
```

It keeps a copy of the files of NUT as they are now in `/var/lib/ups-gui/nut-before-repair`, in the place of that of the repair before, unless nothing changed since; puts back those of the copy that works, replacing what was changed since; starts NUT again, `upsmon` too where the guided setup had it shut the computer down, and the service for the suspend; and waits for the UPS to answer and for `upsmon` to log in to it. It takes no other word, and does nothing without a copy that works: then the guided setup is the way.

### A UPS set up by hand

A UPS with a serial cable, or one only seen over the network, has to be described to NUT:

1. install NUT: the package is `nut`, or `nut-server` and `nut-client` on Debian and Ubuntu;
2. find the driver of your model in [the list of NUT](https://networkupstools.org/stable-hcl.html), and add the UPS to `/etc/nut/ups.conf`, which on Fedora and openSUSE is `/etc/ups/ups.conf`:

   ```ini
   [ups]
       driver = apcsmart      # the one of the list; snmp-ups for a UPS with a network card
       port = /dev/ttyS0      # the serial port; for snmp-ups, the address of the UPS
   ```

3. put `MODE=standalone` in `nut.conf`, in the same folder. On openSUSE with SELinux, the default since Leap 16, no driver starts until NUT leaves `/var/lib/ups`: add `NUT_STATEPATH=/run/nut` there, and `d /run/nut 0770 upsd daemon - -` in a file of `/etc/tmpfiles.d/`;
4. start NUT, now and with the computer: `sudo systemctl enable --now nut-driver-enumerator.service nut-server.service`;
5. have NUT sleep with the computer, so that it does not lose the UPS on the way, with the service that comes with the packages of ups-gui: `sudo systemctl enable ups-gui-nut-sleep.service`.

ups-gui then finds it by itself, and [`--upsmon-setup`](#shutdown-with-no-one-logged-in) sets the shutdown up. [The manual of NUT](https://networkupstools.org/docs/user-manual.chunked/index.html) has the rest.

### Shutdown in a blackout

`upsmon` is the right tool for it: it runs as a service, with no one logged in, and it can have the UPS cut its output once every computer is off. Where it is set up, leave `shutdown` at `never`: the settings then say that NUT does it, and at which limit. The easy interface shows that limit alone, with a button that asks the question of the guided setup again; it needs the UPS plugged in by USB. ups-gui does it for a computer that has no `upsmon`, such as a desktop that is the client of a NAS:

- `charge`: on battery, when the charge is down to `shutdown_charge`.
- `runtime`: on battery, when the runtime left is down to `shutdown_runtime` minutes.
- `time`: after `shutdown_time` minutes on battery, whatever the battery says. It is the one to trust when the charge and the runtime are only estimates.
- `fsd`: only on battery and when NUT gives its order, the `FSD` flag that the `upsmon` of the server sets. A server that goes silent for 15 seconds with the battery almost empty counts as one that gave it.

The first three do not wait for their limit if the UPS says its battery is almost empty (`LB`) or NUT gives its order.

With `shutdown_action = "hibernate"` what is open is saved to the disk and comes back when the computer is turned on. It needs a swap as large as the memory in use, and a system set up to resume from it; where hibernating fails, the computer shuts down. Turned on again with the power still out and the limit still reached, it gives its notice and hibernates again.

A notice says it first: 30 seconds before at the limit chosen, 10 when the battery is almost empty, 5 on the order of NUT, since the UPS is about to cut its output. Its button, or the panel of the icon, stops the shutdown; a more pressing reason starts it again. With the UPS on mains power (no `OB`) the computer is never shut down: the power back calls the shutdown off, an order of NUT included. The notice is given even with the notifications turned off.

Try it first: a button in the settings gives the notice, counts down and asks the system, as in a blackout, then says what would have happened. Nothing is turned off.

What it cannot do:

- It works while the tray icon runs, so in an open session: for the rest there is `upsmon`, [as below](#shutdown-with-no-one-logged-in). Choosing a shutdown in the settings turns the start at login on, and the window warns when it is off.
- The system (logind) must let the session turn the computer off without a password. It does on a desktop with one user logged in; with another user logged in it asks for one, and the shutdown fails and is tried again. The window warns of it.
- A charge the driver only guesses from the voltage of the battery can drop all at once when the power goes: for such a UPS give the driver its runtimes, as below, before choosing a charge or a runtime, or choose a time on battery.

### Shutdown with no one logged in

For that there is `upsmon`, and ups-gui can set it up for the UPS plugged into this computer, at the charge (`shutdown_charge`) or the runtime (`shutdown = "runtime"`) of its settings, or when the UPS says its battery is almost empty (`shutdown = "fsd"`):

```sh
ups-gui --upsmon-setup              # shows the script, to read it
ups-gui --upsmon-setup | sudo sh    # runs it
```

The script tells the driver when the battery counts as almost empty (`ignorelb` and the limit, in `ups.conf`; neither of them for the word of the UPS), gives `upsmon` a user with a password of its own in `upsd.users`, has it watch the UPS in `upsmon.conf`, and starts it as a service. It keeps a copy of each file it changes, named `*.before-ups-gui`, and can be run again after the limit changes. It stops without touching anything when `upsmon` already watches another UPS. `upsmon` then shuts the computer down with no notice to stop it, and does not hibernate it; set `shutdown` to `never` afterwards, since one of the two is enough.

### Runtime and time to a full charge

Many UPSes on `nutdrv_qx` or `blazer_usb` report no runtime. NUT estimates it once the driver is told two runtimes at two loads, from the data sheet of the model, in `ups.conf`:

```ini
[myups]
    driver = nutdrv_qx
    port = auto
    runtimecal = 240,100,720,50   # 240 s at 100 % load, 720 s at 50 %
    chargetime = 21600            # seconds for a full recharge
```

With `chargetime` set, ups-gui also shows the time left to a full charge.

These UPSes do not measure their charge either. The driver guesses it from the voltage of the battery, which tells little until the battery is well down; with `runtimecal` it counts the charge and the runtime down by the clock instead, from the load. Either way ups-gui marks them with ≈: they are estimates, as good as the two runtimes given.

## Reporting a problem

"Report a problem", in the menu of the window and where the UPS does not answer, shows a report, saves it in the folder of the downloads as `ups-gui-report.txt` and opens [the page of the issues](https://github.com/anto294/ups-gui/issues/new?template=bug.yml): say there what happened, and drag the file into it. In a terminal, `ups-gui --report > ups-gui-report.txt` writes the same.

It has the versions of ups-gui and of the system, the desktop, the settings, what there is of NUT and whether it runs, the ids of the USB devices, every value of the UPS, the last blackouts and readings, and the last messages of ups-gui and of NUT. Your name and that of the computer, serial numbers, passwords and network addresses are left out. Nothing is sent by ups-gui: read it first.

## Development

A Cargo workspace of four crates:

- `core/`: what every part shares, with no toolkit in it: the client of `upsd`, the models table, the settings, the texts, when to notify, when to shut down, what a window shows.
- `tray/`: `ups-gui`, the tray icon and the notifications, and the part of the guided setup that runs as root (`tray/src/setup.rs`).
- `kde/`: `ups-gui-kde`, the window of KDE: QML (`kde/qml/Main.qml`) over a QObject written in Rust (`kde/src/window.rs`) through [cxx-qt](https://github.com/KDAB/cxx-qt), with a few lines of C++ that start the Qt application (`kde/cpp/`).
- `gnome/`: `ups-gui-gnome`, the window of GNOME: GTK 4 and libadwaita through [gtk4-rs](https://gtk-rs.org) (`gnome/src/window.rs`, and the guided setup in `gnome/src/setup.rs`).

Beside them, `plasma/` is the panel of KDE Plasma: QML only, which reads what to show from `ups-gui --status`, already in the user's language (`tray/src/applet.rs`). `plasmoidviewer -a io.github.anto294.ups-gui`, of `plasma-sdk`, shows it once it is in `~/.local/share/plasma/plasmoids/` and `ups-gui` runs.

A window only draws: what it shows is made in `core/src/view.rs`, the same for every toolkit.

`scripts/vm-build.sh` copies the sources to a development VM over SSH, runs the tests and builds there. A change must pass:

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

The same checks run on GitHub (`.github/workflows`) in a Debian 13 container, with Rust 1.87 too, the policy on the dependencies (`deny.toml`), the scripts and packaging files (`ci/check-files.sh`), a minute of fuzzing of the reader of what `upsd` answers (`ci/fuzz.sh`, which needs a nightly compiler and `cargo-fuzz`) and the packages themselves. The actions are pinned to a commit, and Dependabot keeps them and the crates current. A tag `v<version>` leaves the packages in a draft release, with their checksums and a signed build provenance.

The texts are in `i18n/`, a file for each language, of which `en.toml` is the reference; a test fails when a text the code asks for is missing, when nothing asks for one that is there, or when a translation has other keys.

The tests need no UPS: `core/src/fake.rs` is a fake `upsd` they start on a port of the computer, and a blackout, a battery that runs out, a driver that goes silent and a server that is gone are tried through the real client. To see the same in the windows and in the notifications, `scripts/fake-upsd.py` is a fake `upsd` to run by hand:

```sh
scripts/fake-upsd.py --port 3500    # then, in the settings of ups-gui: standalone, port 3500
```

It takes commands as it runs: `ob` for a blackout, `lb` for a battery almost empty, `fsd` for the order of NUT to shut down, `ol` for the power back, `stale` for a driver that lost its UPS, `mute` for a server that answers nothing, `none` for one with no UPS, `play` for a whole blackout by itself. The top of the file has them all.

`scripts/update-db.py` writes the models table, `data/models.tsv`, again from NUT's two lists, and `scripts/update-usb.py` the table of the USB ids, `data/usb.tsv`, from the udev rules an installed NUT has.

## Contributing

How to propose a change, what it must meet, and how to build and test: [CONTRIBUTING.md](CONTRIBUTING.md).

## Support the project

ups-gui is free software, made in spare time. If it is useful to you, the simplest way to say so is to ⭐ **star the repository**: it helps other Linux users find it. To support its development, use the **Sponsor** button at the top of this page, or [buy me a coffee](https://buymeacoffee.com/anto294).

## Reporting a vulnerability

See [SECURITY.md](SECURITY.md). Please do not open a public issue for a vulnerability.

## License

[GPL-3.0-or-later](LICENSE). The models table is derived from the hardware compatibility list and the devices dumps library of Network UPS Tools (GPL-2.0-or-later), and the table of the USB ids from its udev rules. Tux, in the app icon, is the Linux mascot first drawn by Larry Ewing.
