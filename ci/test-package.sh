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
# What of ups-gui comes with what is asked for from a repository.
brings() { # <packages of ups-gui to come> <package asked for>...
  local wanted="$1" come
  shift
  come=$(would_install "$@" | sort -u | paste -sd ' ')
  [ "$come" = "$wanted" ] || { echo "$* brings: $come, not: $wanted" >&2; exit 1; }
}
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
    would_install() { apt-get install -s "$@" | sed -n 's/^Inst \(ups-gui[^ ]*\) .*/\1/p'; }
    # By its name alone ups-gui comes with the window of GNOME, the desktop of Debian and Ubuntu, and a
    # window that is asked for comes without the other.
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
  *.rpm)
    # The packages of the build as a repository too, for dnf or zypper to choose among them.
    repository=$(mktemp -d)
    cp "${1%/*}"/*.rpm "$repository/"
    if command -v zypper >/dev/null; then
      ci/zypper-refresh.sh
      # The image of Tumbleweed is older than its repository.
      [[ "$1" != *.tumbleweed.* ]] || zypper --non-interactive dist-upgrade
      zypper addrepo --no-gpgcheck "dir:$repository" ups-gui
      would_install() {
        # It names those that are only suggested too, further down.
        zypper --non-interactive install --dry-run --recommends "$@" |
          sed -n '/ NEW packages* .* going to be installed:$/,/^$/p' | tr -s ' ' '\n' | grep '^ups-gui'
      }
      plasma="plasma6-workspace"
    else
      dnf -y install createrepo_c
      createrepo_c "$repository"
      # It ends as if it had failed, since nothing is installed.
      would_install() {
        { dnf install --assumeno --repofrompath="ups-gui,file://$repository" --setopt=ups-gui.gpgcheck=0 \
          --setopt=install_weak_deps=True "$@" || true; } | sed -n 's/^ \(ups-gui[^ ]*\) .*/\1/p'
      }
      plasma="plasma-workspace"
    fi
    # Here the packages know the desktop: by its name alone ups-gui comes with the window made for the one
    # that is there, and with the panel on KDE Plasma. A window that is asked for comes without the other.
    case "$window" in
      gnome)
        brings "ups-gui ups-gui-gnome" ups-gui
        brings "ups-gui ups-gui-gnome" ups-gui gnome-shell
        brings "ups-gui ups-gui-gnome" ups-gui-gnome ;;
      kde)
        brings "ups-gui ups-gui-kde ups-gui-plasma" ups-gui "$plasma"
        brings "ups-gui ups-gui-kde" ups-gui lxqt-session
        brings "ups-gui ups-gui-kde" ups-gui-kde
        brings "ups-gui ups-gui-kde ups-gui-plasma" ups-gui-kde ups-gui-plasma ;;
    esac
    if command -v zypper >/dev/null; then
      zypper removerepo ups-gui
      zypper --non-interactive install --no-recommends --allow-unsigned-rpm "${@/#/./}"
    else
      dnf -y install --setopt=install_weak_deps=False "${@/#/./}"
    fi
    list=(rpm -ql) again=() ;;
  *)
    echo "unknown package: $1" >&2; exit 2 ;;
esac

id=io.github.anto294.ups-gui
test -f "/usr/share/applications/$id.desktop"
test -f "/usr/share/metainfo/$id.metainfo.xml"
test -f "/usr/share/polkit-1/actions/$id.policy"
test -f "/usr/share/icons/hicolor/scalable/apps/$id.svg"
# A container may leave the manual pages out of what it unpacks: the list of the package has them. It is
# read to its end: what writes it fails where no one reads the rest.
"${list[@]}" ups-gui | grep 'man1/ups-gui\.1' >/dev/null
"${list[@]}" "ups-gui-$window" | grep "man1/ups-gui-$window\.1" >/dev/null

# The service that has NUT sleep with the computer comes turned off: the guided setup turns it on.
unit=ups-gui-nut-sleep.service
written=/etc/systemd/system/$unit
link=/etc/systemd/system/sleep.target.wants/$unit
test -f "/usr/lib/systemd/system/$unit"
test ! -e "$written"
test ! -L "$link"
# Those that ups-gui wrote in /etc up to 0.5.1 make room for it at an update, and what was on stays on.
# There is no rpm as old as that.
if [ ${#again[@]} -gt 0 ]; then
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
fi

for program in ups-gui "ups-gui-$window"; do
  "$program" --version
  "$program" --help >/dev/null
  # A library that is not there is a dependency the package does not declare.
  if ldd "$(command -v "$program")" | grep 'not found'; then exit 1; fi
done

# What the trial itself needs, and the packages do not: installed only now. Any desktop has Mesa, which
# draws where there is no graphics card.
case "$1" in
  *.deb) apt-get install -y --no-install-recommends python3 xvfb xauth dbus fonts-dejavu-core ;;
  *.rpm)
    if command -v zypper >/dev/null; then
      zypper --non-interactive install --no-recommends \
        python3 xvfb-run xauth dbus-1-daemon dejavu-fonts Mesa-dri
    else
      dnf -y install --setopt=install_weak_deps=False \
        python3 xorg-x11-server-Xvfb xorg-x11-xauth dbus-daemon dejavu-sans-fonts libglvnd-gles mesa-dri-drivers
    fi ;;
  *) pacman -S --noconfirm --needed python xorg-server-xvfb xorg-xauth dbus ttf-dejavu ;;
esac

# Every page of the window opens, with the fake upsd behind it, and draws a picture of itself.
export HOME=/tmp/home XDG_RUNTIME_DIR=/tmp/run
mkdir -p "$HOME/.config/ups-gui" "$XDG_RUNTIME_DIR" dist/pictures
chmod 700 "$XDG_RUNTIME_DIR"
printf 'port = 3493\nadvanced = true\n' > "$HOME/.config/ups-gui/config.toml"
(sleep 600 | python3 scripts/fake-upsd.py) &
sleep 2
# The one of xvfb-run has too few colours for OpenGL on openSUSE.
screen='-screen 0 1280x1024x24'
for page in overview details history graphs settings setup report about; do
  picture="dist/pictures/$window-$page.png"
  rm -f "$picture"
  # LIBGL: a container has no graphics card.
  LIBGL_ALWAYS_SOFTWARE=1 UPS_GUI_SCREENSHOT="$picture" \
    timeout 60 dbus-run-session -- xvfb-run -a -s "$screen" "ups-gui-$window" --page="$page" 2>&1 | tee /tmp/window.log
  test -s "$picture"
  # A QML module that is missing, or a part of the window that failed to load.
  if grep -E 'module ".*" is not installed|is not a type|Type .* unavailable|TypeError' /tmp/window.log; then exit 1; fi
done
# The tray icon finds the window that is installed.
LIBGL_ALWAYS_SOFTWARE=1 UPS_GUI_SCREENSHOT=/tmp/window.png \
  timeout 60 dbus-run-session -- xvfb-run -a -s "$screen" ups-gui --window >/dev/null 2>&1
test -s /tmp/window.png
echo "installed and ran: $*"
kill %1
