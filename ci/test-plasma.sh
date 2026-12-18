#!/usr/bin/env bash
# Installs the tray icon and the panel of Plasma in a fresh container of their distribution, with
# the dependencies they declare, and has Plasma load the panel against the fake upsd:
#
#   ci/test-plasma.sh dist/ups-gui_*.deb dist/ups-gui-plasma_*.deb
set -euo pipefail

case "$1" in
  *.deb)
    export DEBIAN_FRONTEND=noninteractive
    apt-get update
    apt-get install -y --no-install-recommends "${@/#/./}"
    # What the trial needs, and the packages do not: a desktop of Plasma to put the panel on.
    apt-get install -y --no-install-recommends plasma-sdk plasma-desktop python3 xvfb xauth dbus ;;
  *.pkg.tar.zst)
    pacman -Syu --noconfirm
    pacman -U --noconfirm "$@"
    pacman -S --noconfirm --needed plasma-sdk plasma-desktop python xorg-server-xvfb xorg-xauth dbus ;;
  *)
    echo "unknown package: $1" >&2; exit 2 ;;
esac

applet=io.github.anto294.ups-gui
test -f "/usr/share/plasma/plasmoids/$applet/metadata.json"
test -f "/usr/share/plasma/plasmoids/$applet/contents/ui/main.qml"

export HOME=/tmp/home XDG_RUNTIME_DIR=/tmp/run XDG_CURRENT_DESKTOP=KDE
mkdir -p "$HOME/.config/ups-gui" "$XDG_RUNTIME_DIR"
chmod 700 "$XDG_RUNTIME_DIR"
printf 'port = 3493\n' > "$HOME/.config/ups-gui/config.toml"
(sleep 600 | python3 scripts/fake-upsd.py) &
sleep 2

# In one session: the icon reads the UPS and, with the panel installed, holds its name on the bus
# in place of the icon; then Plasma loads the panel, which reads what it shows.
# LIBGL and QT_QUICK_BACKEND: a container has no graphics card. QT_FORCE_STDERR_LOGGING: Qt would
# write to the journal, where there is one.
# Expanded in the session, not here.
# shellcheck disable=SC2016
LIBGL_ALWAYS_SOFTWARE=1 QT_QUICK_BACKEND=software timeout 120 dbus-run-session -- bash -c '
  set -euo pipefail
  ups-gui --hidden & icon=$!
  sleep 5
  dbus-send --session --print-reply --dest=org.freedesktop.DBus /org/freedesktop/DBus \
    org.freedesktop.DBus.NameHasOwner string:io.github.anto294.UpsGui | grep -q "boolean true"
  ups-gui --status | tee /tmp/status.json
  grep -q "\"heading\"" /tmp/status.json
  QT_FORCE_STDERR_LOGGING=1 QT_LOGGING_RULES="kf.plasma.core=true;qml*=true;js*=true" xvfb-run -a timeout 20 \
    plasmoidviewer -a io.github.anto294.ups-gui > /tmp/plasma.log 2>&1 || true
  kill $icon
'
cat /tmp/plasma.log
# The panel loaded and read what ups-gui shows. Any line of its own in the log, or a module it
# imports that is not there, is a warning or an error.
grep -q 'ups-gui: the state is read' /tmp/plasma.log
if grep -E "plasmoids/$applet/|Applet invalid|module \".*\" is not installed" /tmp/plasma.log; then
  exit 1
fi
echo "installed and loaded: $*"
kill %1
