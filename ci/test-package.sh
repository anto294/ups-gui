#!/usr/bin/env bash
# Installs built packages in a fresh container of their distribution, with the dependencies they
# declare and nothing else, and runs them there against the fake upsd:
#
#   ci/test-package.sh kde dist/ups-gui_*.deb dist/ups-gui-kde_*.deb
#
# The first argument is the window the packages bring, kde or gnome.
set -euo pipefail

window="$1"
shift
case "$1" in
  *.deb)
    export DEBIAN_FRONTEND=noninteractive
    # The packages of the build as a repository too, for apt to choose among them.
    repository=$(mktemp -d)
    chmod 755 "$repository"
    for deb in "${1%/*}"/*.deb; do
      dpkg-deb --field "$deb"
      printf 'Filename: ./%s\nSize: %s\nSHA256: %s\n\n' \
        "${deb##*/}" "$(stat -c %s "$deb")" "$(sha256sum "$deb" | cut -d ' ' -f 1)"
    done > "$repository/Packages"
    echo "deb [trusted=yes] file:$repository ./" > /etc/apt/sources.list.d/ups-gui.list
    apt-get update
    # As a computer is: on a system that is behind with its updates, apt may leave out a package that
    # is only recommended.
    apt-get dist-upgrade -y
    # By its name alone ups-gui comes with the window of GNOME, the desktop of Debian and Ubuntu, and a
    # window that is asked for comes without the other.
    brings() { # <packages of ups-gui to come> <package asked for>...
      local wanted="$1" come
      shift
      come=$(apt-get install -s "$@" | sed -n 's/^Inst \(ups-gui[^ ]*\) .*/\1/p' | sort | xargs)
      [ "$come" = "$wanted" ] || { echo "apt install $* brings: $come, not: $wanted" >&2; exit 1; }
    }
    case "$window" in
      gnome)
        brings "ups-gui ups-gui-gnome" ups-gui
        brings "ups-gui ups-gui-gnome" ups-gui-gnome ;;
      kde) brings "ups-gui ups-gui-kde ups-gui-plasma" ups-gui-kde ups-gui-plasma ;;
    esac
    rm /etc/apt/sources.list.d/ups-gui.list
    apt-get install -y --no-install-recommends "${@/#/./}"
    list=(dpkg -L) again=(dpkg -i) ;;
  *.pkg.tar.zst)
    pacman -Syu --noconfirm
    pacman -U --noconfirm "$@"
    list=(pacman -Qlq) again=(pacman -U --noconfirm) ;;
  *)
    echo "unknown package: $1" >&2; exit 2 ;;
esac

id=io.github.anto294.ups-gui
test -f "/usr/share/applications/$id.desktop"
test -f "/usr/share/metainfo/$id.metainfo.xml"
test -f "/usr/share/polkit-1/actions/$id.policy"
test -f "/usr/share/icons/hicolor/scalable/apps/$id.svg"
# A container may leave the manual pages out of what it unpacks: the list of the package has them.
"${list[@]}" ups-gui | grep -q 'man1/ups-gui\.1'
"${list[@]}" "ups-gui-$window" | grep -q "man1/ups-gui-$window\.1"

# The service that has NUT sleep with the computer comes turned off: the guided setup turns it on.
unit=ups-gui-nut-sleep.service
written=/etc/systemd/system/$unit
link=/etc/systemd/system/sleep.target.wants/$unit
test -f "/usr/lib/systemd/system/$unit"
test ! -e "$written"
test ! -L "$link"
# Those that ups-gui wrote in /etc up to 0.5.1 make room for it at an update, and what was on stays on.
mkdir -p "${link%/*}"
for old in ci/sleep-service/*.service; do
  cp "$old" "$written"
  ln -sf "$written" "$link"
  "${again[@]}" "$1"
  test ! -e "$written"
  test "$(readlink "$link")" = "/usr/lib/systemd/system/$unit"
done
# One turned off stays off, and one changed by hand stays.
cp "$old" "$written"
rm "$link"
"${again[@]}" "$1"
test ! -e "$written"
test ! -L "$link"
echo '# changed' | cat "$old" - > "$written"
"${again[@]}" "$1"
test -f "$written"
rm "$written"

for program in ups-gui "ups-gui-$window"; do
  "$program" --version
  "$program" --help >/dev/null
  # A library that is not there is a dependency the package does not declare.
  if ldd "$(command -v "$program")" | grep 'not found'; then exit 1; fi
done

# What the trial itself needs, and the packages do not: installed only now.
case "$1" in
  *.deb) apt-get install -y --no-install-recommends python3 xvfb xauth dbus fonts-dejavu-core ;;
  *) pacman -S --noconfirm --needed python xorg-server-xvfb xorg-xauth dbus ttf-dejavu ;;
esac

# Every page of the window opens, with the fake upsd behind it, and draws a picture of itself.
export HOME=/tmp/home XDG_RUNTIME_DIR=/tmp/run
mkdir -p "$HOME/.config/ups-gui" "$XDG_RUNTIME_DIR" dist/pictures
chmod 700 "$XDG_RUNTIME_DIR"
printf 'port = 3493\nadvanced = true\n' > "$HOME/.config/ups-gui/config.toml"
(sleep 600 | python3 scripts/fake-upsd.py) &
sleep 2
for page in overview details history graphs settings setup report about; do
  picture="dist/pictures/$window-$page.png"
  rm -f "$picture"
  # LIBGL: a container has no graphics card.
  LIBGL_ALWAYS_SOFTWARE=1 UPS_GUI_SCREENSHOT="$picture" \
    timeout 60 dbus-run-session -- xvfb-run -a "ups-gui-$window" --page="$page" 2>&1 | tee /tmp/window.log
  test -s "$picture"
  # A QML module that is missing, or a part of the window that failed to load.
  if grep -E 'module ".*" is not installed|is not a type|Type .* unavailable|TypeError' /tmp/window.log; then exit 1; fi
done
# The tray icon finds the window that is installed.
LIBGL_ALWAYS_SOFTWARE=1 UPS_GUI_SCREENSHOT=/tmp/window.png \
  timeout 60 dbus-run-session -- xvfb-run -a ups-gui --window >/dev/null 2>&1
test -s /tmp/window.png
echo "installed and ran: $*"
kill %1
