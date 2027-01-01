# Fedora and openSUSE packages of ups-gui: ci/build-rpm.sh builds them in a container of each.
#
# By hand, from a source archive named like the one of GitHub:
#   rpmbuild -ba packaging/rpm/ups-gui.spec
# A commit that is no release passes --define "snapshot git<date>.<commit>", and comes before the
# release it leads to.

%global app_id io.github.anto294.ups-gui
# Fedora defines it, openSUSE does not.
%{!?_metainfodir:%global _metainfodir %{_datadir}/metainfo}
# The release profile strips the programs: there are no symbols to keep apart.
%global debug_package %{nil}
# Fedora has flags of its own for Rust, which leave the symbols in: the release profile is to be the
# same everywhere. On ARM the GCC of openSUSE Leap asks the linker to mend a flaw of the first
# Cortex-A53; lld, which the window of KDE needs, does not know how, and is not asked.
%global flags %{nil}
%if 0%{?suse_version}
%ifarch aarch64
%global flags -Clink-arg=-mno-fix-cortex-a53-835769
%endif
%global plasma plasma6-workspace
%else
%global plasma plasma-workspace
%endif

Name:           ups-gui
Version:        0.6.1%{?snapshot:~%{snapshot}}
Release:        1%{?dist}
Summary:        Monitor a UPS managed by NUT from the system tray

License:        GPL-3.0-or-later AND GPL-2.0-or-later AND CC0-1.0
URL:            https://github.com/anto294/ups-gui
Source0:        %{url}/archive/v%{version}/%{name}-%{version}.tar.gz

ExclusiveArch:  x86_64 aarch64

BuildRequires:  cargo >= 1.87
BuildRequires:  rust >= 1.87
BuildRequires:  gcc-c++
BuildRequires:  lld
BuildRequires:  pkgconfig(Qt6Core)
BuildRequires:  pkgconfig(Qt6Gui)
BuildRequires:  pkgconfig(Qt6Qml)
BuildRequires:  pkgconfig(Qt6Quick)
BuildRequires:  pkgconfig(Qt6QuickControls2)
BuildRequires:  pkgconfig(Qt6Widgets)
BuildRequires:  pkgconfig(gtk4) >= 4.14
BuildRequires:  pkgconfig(libadwaita-1) >= 1.5
BuildRequires:  desktop-file-utils
BuildRequires:  systemd-rpm-macros
%if 0%{?suse_version}
BuildRequires:  AppStream
%else
BuildRequires:  appstream
%endif

Requires:       hicolor-icon-theme
# A window: the one made for the desktop that is there, with the panel on KDE Plasma, and that of GNOME
# where nothing tells. Who asks for one by its name gets that alone.
Recommends:     %{name}-window
Suggests:       %{name}-gnome
Recommends:     (%{name}-gnome if gnome-shell)
Recommends:     (%{name}-kde if (%{plasma} or lxqt-session))
Recommends:     (%{name}-plasma if %{plasma})
# By its name: Tumbleweed has another that stands for it, at odds with sudo.
%if 0%{?suse_version}
Recommends:     pkexec
%else
Recommends:     polkit
%endif
Suggests:       nut
Suggests:       power-profiles-daemon
%{?systemd_requires}

%description
ups-gui watches a UPS managed by Network UPS Tools, on this computer or on a
NUT server of the network. An icon in the system tray shows the charge and the
state, notifications tell when the power goes and comes back, and the blackouts
are kept in a history. A guided setup installs and configures NUT for a UPS
plugged in by USB.

It never commands the UPS. Where upsmon does not do it, it can shut the computer
down in a blackout, if the settings ask for it: at a charge of the battery, at a
runtime left, after a time on battery or when NUT orders it.

This package has the tray icon and the notifications. The window is in
ups-gui-kde, for KDE Plasma and LXQt, or ups-gui-gnome, for GNOME and the other
desktops. On GNOME the icon needs the AppIndicator extension; without it the
notifications and the window remain.

%package kde
Summary:        Monitor a UPS managed by NUT: window for KDE Plasma
Provides:       %{name}-window = %{version}-%{release}
Requires:       %{name}%{?_isa} = %{version}-%{release}
%if 0%{?suse_version}
Requires:       kf6-kirigami-imports
Requires:       kf6-qqc2-desktop-style
Requires:       qt6-declarative-imports
Requires:       libQt6Svg6
Recommends:     kf6-breeze-icons
Recommends:     qt6-wayland
%else
Requires:       kf6-kirigami
Requires:       kf6-qqc2-desktop-style
Requires:       qt6-qtsvg
Recommends:     breeze-icon-theme
Recommends:     qt6-qtwayland
%endif

%description kde
ups-gui watches a UPS managed by Network UPS Tools, from the system tray.

This package has its window for KDE Plasma and LXQt, made with Kirigami: an
overview, every variable of the UPS, the history of the blackouts, graphs and
the settings.

%package gnome
Summary:        Monitor a UPS managed by NUT: window for GNOME
Provides:       %{name}-window = %{version}-%{release}
Requires:       %{name}%{?_isa} = %{version}-%{release}
Requires:       adwaita-icon-theme

%description gnome
ups-gui watches a UPS managed by Network UPS Tools, from the system tray.

This package has its window for GNOME and the other GTK desktops, made with
libadwaita: an overview, every variable of the UPS, the history of the
blackouts, graphs and the settings.

%package plasma
Summary:        Monitor a UPS managed by NUT: panel for KDE Plasma
BuildArch:      noarch
Requires:       %{name} = %{version}-%{release}
Requires:       %{plasma} >= 6.0
%if 0%{?suse_version}
Requires:       plasma5support6
%else
Requires:       plasma5support
%endif

%description plasma
ups-gui watches a UPS managed by Network UPS Tools, from the system tray.

This package has its panel in the system tray of KDE Plasma, beside those of the
battery and of the network: the charge, the state and the time on battery, with
the button that stops a shutdown. On Plasma it takes the place of the icon.

%prep
%autosetup -p1

%build
# The crates of Cargo.lock are downloaded here, not in the home of who builds.
export CARGO_HOME="$PWD/cargo-home" RUSTFLAGS="%{flags}"
cargo build --release --locked --workspace

%install
install -Dm755 target/release/ups-gui target/release/ups-gui-kde target/release/ups-gui-gnome -t %{buildroot}%{_bindir}
cd packaging/linux
install -Dm644 %{app_id}.desktop -t %{buildroot}%{_datadir}/applications
install -Dm644 %{app_id}.metainfo.xml -t %{buildroot}%{_metainfodir}
install -Dm644 %{app_id}.svg -t %{buildroot}%{_datadir}/icons/hicolor/scalable/apps
install -Dm644 %{app_id}.policy -t %{buildroot}%{_datadir}/polkit-1/actions
install -Dm644 ups-gui-nut-sleep.service -t %{buildroot}%{_unitdir}
install -Dm644 ups-gui.1 ups-gui-kde.1 ups-gui-gnome.1 -t %{buildroot}%{_mandir}/man1
cd ../../plasma
install -Dm644 metadata.json -t %{buildroot}%{_datadir}/plasma/plasmoids/%{app_id}
install -Dm644 contents/ui/main.qml -t %{buildroot}%{_datadir}/plasma/plasmoids/%{app_id}/contents/ui

%check
export CARGO_HOME="$PWD/cargo-home" RUSTFLAGS="%{flags}"
cargo test --release --locked -p ups-gui-core -p ups-gui
desktop-file-validate %{buildroot}%{_datadir}/applications/%{app_id}.desktop
appstreamcli validate --no-net %{buildroot}%{_metainfodir}/%{app_id}.metainfo.xml

# The service for the sleep is off until the guided setup, or who looks after the computer, turns
# it on: these only take away what turned it on, with the package.
%post
%systemd_post ups-gui-nut-sleep.service

%preun
%systemd_preun ups-gui-nut-sleep.service

%files
%license LICENSE
%doc README.md CHANGELOG.md
%{_bindir}/ups-gui
%{_mandir}/man1/ups-gui.1*
%{_datadir}/applications/%{app_id}.desktop
%{_metainfodir}/%{app_id}.metainfo.xml
%{_datadir}/icons/hicolor/scalable/apps/%{app_id}.svg
%{_datadir}/polkit-1/actions/%{app_id}.policy
%{_unitdir}/ups-gui-nut-sleep.service

%files kde
%{_bindir}/ups-gui-kde
%{_mandir}/man1/ups-gui-kde.1*

%files gnome
%{_bindir}/ups-gui-gnome
%{_mandir}/man1/ups-gui-gnome.1*

%files plasma
%{_datadir}/plasma/plasmoids/%{app_id}

%changelog
* Fri Jan 01 2027 anto294 <10341813+anto294@users.noreply.github.com> - 0.6.1-1
- The notice that the computer is about to shut down comes up on screen, whatever was there before.
- A power cut no longer empties the history of the blackouts, the settings just saved and a guided setup just done.
- A computer that went off in a blackout is not taken for one that stayed on.
- The icon stays in the bar of GNOME after an update, and answers a click on Linux Mint.
- The window comes forward on Wayland when it is asked for.
- The notifications say in their title what happened.
- zbus 5.19.3, without RUSTSEC-2026-0752.

* Thu Dec 31 2026 anto294 <10341813+anto294@users.noreply.github.com> - 0.6.0-1
- First packages for Fedora and openSUSE
