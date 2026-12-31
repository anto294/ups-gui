#!/usr/bin/env bash
# Sets NUT up from nothing with the guided setup, as who has just bought a UPS does: in a container of
# the distribution where systemd runs and NUT is not there, with the built package and a made-up UPS
# on USB. Not run inside a container, as the other trials are, but where the containers are started:
#
#   ci/test-setup.sh debian:trixie dist/ups-gui_*.deb
#
# ENGINE starts them: docker, or podman.
set -euo pipefail

image="$1"
package="$2"
engine="${ENGINE:-docker}"

name="ups-gui-setup-$$"
usb=$(mktemp -d)
trap '"$engine" rm -f "$name" >/dev/null 2>&1 || true; rm -rf "$usb"' EXIT

# What the kernel tells of a UPS that NUT has in its table, by the ids of its maker and its product.
mkdir "$usb/1-1"
echo 0665 > "$usb/1-1/idVendor"
echo 5161 > "$usb/1-1/idProduct"
chmod -R a+rX "$usb"

# podman gives systemd what it asks of a container by itself, docker has to be told.
case "$engine" in
  *podman) options=(--systemd=always) ;;
  *) options=(--privileged --cgroupns=private --tmpfs /run --tmpfs /run/lock -e container=docker) ;;
esac
# The images of Debian and Ubuntu keep every service from starting (policy-rc.d). A computer does not.
"$engine" run -d --name "$name" "${options[@]}" \
  -v "$PWD:/src:ro" -v "$usb:/sys/bus/usb/devices:ro" "$image" bash -c '
    if command -v apt-get; then
      export DEBIAN_FRONTEND=noninteractive
      apt-get update
      apt-get install -y --no-install-recommends systemd systemd-sysv udev
      rm -f /usr/sbin/policy-rc.d
    elif command -v zypper; then
      /src/ci/zypper-refresh.sh
      if grep -q tumbleweed /etc/os-release; then zypper --non-interactive dist-upgrade; fi
      zypper --non-interactive install --no-recommends systemd udev awk
    elif command -v dnf; then
      dnf -y install --setopt=install_weak_deps=False systemd systemd-udev gawk
    else
      pacman -Syu --noconfirm
    fi
    exec /sbin/init' >/dev/null
for _ in $(seq 180); do
  state=$("$engine" exec "$name" systemctl is-system-running 2>/dev/null || true)
  case "$state" in running | degraded) break ;; esac
  sleep 1
done
case "$state" in running | degraded) ;; *) "$engine" logs "$name" | tail -20; exit 1 ;; esac

"$engine" exec -i "$name" bash -s -- "$package" <<'INSIDE'
set -euo pipefail
export DEBIAN_FRONTEND=noninteractive LC_ALL=C.UTF-8
cd /src
case "$1" in
  *.deb) apt-get install -y --no-install-recommends "./$1" ;;
  *.pkg.tar.zst) pacman -U --noconfirm "$1" ;;
  *)
    if command -v zypper; then
      zypper --non-interactive install --no-recommends --allow-unsigned-rpm "./$1"
    else
      dnf -y install --setopt=install_weak_deps=False "./$1"
    fi ;;
esac >/dev/null 2>&1
if command -v upsd; then echo "NUT is there already" >&2; exit 1; fi

# The driver NUT has for a UPS that is made up, in the place of the one that would look for it on USB. It
# takes the limit of the shutdown from ups.conf, as that one does.
printf 'ups.status: OL\nbattery.charge: 100\nbattery.runtime: 1800\n' > /srv/trial.dev
cat > /srv/driver <<'DRIVER'
#!/bin/bash
limit=()
while read -r name _ value; do
  case "$name" in
    ignorelb) limit+=(-x "$name") ;;
    override.*) limit+=(-x "$name=$value") ;;
  esac
done < "$(ls /etc/nut/ups.conf /etc/ups/ups.conf 2>/dev/null)"
for dir in /usr/libexec/nut /usr/lib/nut /usr/libexec/ups/driver; do
  if [ -x "$dir/dummy-ups" ]; then
    exec -a nutdrv_qx "$dir/dummy-ups" -F -s ups -x port=/srv/trial.dev "${limit[@]}"
  fi
done
DRIVER
chmod +x /srv/driver
mkdir -p /etc/systemd/system/nut-driver@.service.d
printf '[Service]\nType=simple\nExecStart=\nExecStart=/srv/driver\nExecStop=\n' \
  > /etc/systemd/system/nut-driver@.service.d/trial.conf

# What is to be so once NUT is set up: now, and at the next start of the computer.
at_work() {
  test "$(upsc ups@localhost ups.status 2>/dev/null)" = OL
  for unit in nut-server.service nut-monitor.service; do timeout 20 bash -c "until systemctl -q is-active $unit; do sleep 1; done"; done
  for unit in nut-server.service nut-monitor.service ups-gui-nut-sleep.service; do systemctl -q is-enabled "$unit"; done
  echo "$1: $((SECONDS - began)) s"
}
# The journal says why, where something does not go as it should.
trap '[ $? = 0 ] || journalctl -b --no-pager -o short-monotonic -u "nut*" | tail -40' EXIT

# Something else is installing, as the updates of a desktop in the background do: it is waited for.
if command -v zypper >/dev/null; then
  (sleep 8 | zypper --non-interactive shell >/dev/null 2>&1) &
elif command -v pacman >/dev/null; then
  touch /var/lib/pacman/db.lck
  (sleep 8; rm /var/lib/pacman/db.lck) &
fi
sleep 1
# NUT comes from the network, which may take a while: not two minutes.
began=$SECONDS
timeout 120 ups-gui --setup-nut 0665:5161 charge=30
at_work "set up from nothing, to shut down at 30 %"
test "$(upsc ups@localhost battery.charge.low 2>/dev/null)" = 30

# With the server just refused by systemd for having started too often, as one with no settings is.
for _ in 1 2 3 4 5 6; do systemctl restart nut-server.service 2>/dev/null || true; done
if systemctl -q is-active nut-server.service; then echo "nut-server was not refused" >&2; exit 1; fi
began=$SECONDS
timeout 60 ups-gui --setup-nut 0665:5161 low
at_work "set up again, to shut down at the word of the UPS"
test -z "$(upsc ups@localhost battery.charge.low 2>/dev/null)"

began=$SECONDS
timeout 60 ups-gui --repair-nut
at_work "repaired"

# This computer was the client of a NAS, which calls its UPS by the same name: that stays as it is, and the
# user is told what is in the way.
upsmon_conf=/etc/nut/upsmon.conf
[ -f "$upsmon_conf" ] || upsmon_conf=/etc/ups/upsmon.conf
nas="MONITOR ups@192.0.2.1 1 me secret secondary"
sed -i "s/^MONITOR .*/$nas/" "$upsmon_conf"
began=$SECONDS
if timeout 60 ups-gui --setup-nut 0665:5161 low 2>/tmp/said; then echo "the UPS of the NAS was taken for this one" >&2; exit 1; fi
grep -F ups@192.0.2.1 /tmp/said
grep -qxF "$nas" "$upsmon_conf"
echo "the client of a NAS is left alone: $((SECONDS - began)) s"

# To leave the computer on: upsmon, with nothing to watch, is off, now and at the next start.
sed -i '/^MONITOR /d' "$upsmon_conf"
began=$SECONDS
timeout 60 ups-gui --setup-nut 0665:5161
test "$(upsc ups@localhost ups.status 2>/dev/null)" = OL
if systemctl -q is-enabled nut-monitor.service || systemctl -q is-active nut-monitor.service; then
  echo "upsmon is on, with nothing to watch" >&2
  exit 1
fi
echo "set up to leave the computer on: $((SECONDS - began)) s"
INSIDE
echo "set up: $image"
