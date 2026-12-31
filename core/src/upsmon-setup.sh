#!/bin/sh
# Sets upsmon up to shut this computer down in a blackout, with no one logged in too.
# Written by ups-gui for the UPS and the limit of its settings. Read it, then run it as root:
#
#     ups-gui --upsmon-setup | sudo sh
#
# It can be run again: what it wrote the time before is replaced. The first time it keeps a copy
# of each file it changes, beside it, named *.before-ups-gui.
set -eu

@VALUES@

say() { printf '%s\n' "ups-gui: $*"; }
fail() { say "$*" >&2; exit 1; }

[ "$(id -u)" -eq 0 ] || fail "$text_root"
[ -f "$conf/ups.conf" ] || fail "$conf/ups.conf: $text_missing"
command -v systemctl >/dev/null || fail "$text_systemd"

umask 077
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# The UPSes upsmon watches that ups-gui did not give it: one of this computer by its name alone, one of
# another as name@computer, which may well have the same name. A line whose password no one has filled in,
# as openSUSE puts there for an example, is of no one.
watched() {
    awk -v user="$user" -v here="$(uname -n)" '
        $1 == "MONITOR" && $4 != user && $5 !~ /^"?@.*@"?$/ {
            ups = name = host = $2
            gsub(/"/, "", ups); gsub(/"/, "", name); gsub(/"/, "", host)
            sub(/@.*/, "", name)
            if (!sub(/^[^@]*@/, "", host)) host = "localhost"
            sub(/:[0-9]+$/, "", host)
            if (host == "localhost" || host == here || host == "[::1]" || host ~ /^127\./) ups = name
            print ups
        }
    ' "$conf/upsmon.conf"
}

# The section of the UPS in ups.conf, and whether upsmon watches another UPS already: that is a
# setup of someone else, and no script knows what it is for.
awk -v ups="$ups" '
    /^[ \t]*\[/ { name = $0; sub(/^[ \t]*\[[ \t]*/, "", name); sub(/[ \t]*\].*/, "", name); if (name == ups) found = 1 }
    END { exit !found }
' "$conf/ups.conf" || fail "$conf/ups.conf: [$ups]: $text_missing"
theirs=
if [ -f "$conf/upsmon.conf" ]; then
    others=$(watched | grep -vFx -e "$ups" || true)
    # One line for all.
    # shellcheck disable=SC2086
    [ -z "$others" ] || fail "$text_others" $others
    theirs=$(watched)
fi

# A copy of a file, the first time, and the file itself with the rights of ups.conf if it is new.
keep() {
    if [ ! -f "$1" ]; then
        : > "$1"
        chown --reference="$conf/ups.conf" "$1"
        chmod 640 "$1"
    elif [ ! -f "$1.before-ups-gui" ]; then
        cp -p "$1" "$1.before-ups-gui"
    fi
}
# Puts what was worked out in the place of a file: written over, it keeps its owner and rights.
put() { cat "$work/new" > "$1"; }

# ups.conf: when the driver says the battery is almost empty (LB), which is when upsmon acts. With
# ignorelb it goes by the limit here and not by what the UPS says; with no limit, by the UPS.
keep "$conf/ups.conf"
awk -v ups="$ups" -v name_of_limit="$limit_name" -v value="$limit_value" '
    /^[ \t]*\[/ {
        name = $0; sub(/^[ \t]*\[[ \t]*/, "", name); sub(/[ \t]*\].*/, "", name)
        mine = (name == ups)
        print
        if (mine && name_of_limit != "") {
            print "    # ups-gui: the limit of the shutdown"
            print "    ignorelb"
            print "    " name_of_limit " = " value
        }
        next
    }
    mine && /^[ \t]*(# ups-gui:|ignorelb[ \t]*$|override\.battery\.(charge|runtime)\.low[ \t]*=)/ { next }
    { print }
' "$conf/ups.conf" > "$work/new"
put "$conf/ups.conf"

# A MONITOR line for this UPS that is not of ups-gui stays, with its user.
if [ -z "$theirs" ]; then
    # upsd.users: the user upsmon logs in as, with a password no one needs to know.
    password=$(od -An -N 24 -tx1 /dev/urandom | tr -d ' \n')
    # Before NUT 2.8 the computer the UPS is on was called master.
    case $(upsmon -V 2>&1 || true) in
        *" 2."[0-7].*) role=master ;;
        *) role=primary ;;
    esac
    keep "$conf/upsd.users"
    awk -v user="$user" '
        /^[ \t]*\[/ { name = $0; sub(/^[ \t]*\[[ \t]*/, "", name); sub(/[ \t]*\].*/, "", name); mine = (name == user) }
        !mine { print }
    ' "$conf/upsd.users" > "$work/new"
    printf '[%s]\n    password = %s\n    upsmon %s\n' "$user" "$password" "$role" >> "$work/new"
    put "$conf/upsd.users"

    # upsmon.conf: the UPS to watch, and how to shut down where nothing says it yet.
    keep "$conf/upsmon.conf"
    awk '$1 != "MONITOR" { print }' "$conf/upsmon.conf" > "$work/new"
    printf 'MONITOR %s 1 %s %s %s\n' "$ups@$server" "$user" "$password" "$role" >> "$work/new"
    put "$conf/upsmon.conf"
fi
keep "$conf/upsmon.conf"
grep -Eq '^[[:space:]]*MINSUPPLIES[[:space:]]' "$conf/upsmon.conf" ||
    printf 'MINSUPPLIES 1\n' >> "$conf/upsmon.conf"
grep -Eq '^[[:space:]]*SHUTDOWNCMD[[:space:]]' "$conf/upsmon.conf" ||
    printf 'SHUTDOWNCMD "/sbin/shutdown -h +0"\n' >> "$conf/upsmon.conf"

# nut.conf: without a mode the services do not start.
if ! grep -Esq '^[[:space:]]*MODE=["'\'']?(standalone|netserver|manual)' "$conf/nut.conf"; then
    keep "$conf/nut.conf"
    awk '!/^[ \t]*MODE=/ { print } END { print "MODE=standalone" }' "$conf/nut.conf" > "$work/new"
    put "$conf/nut.conf"
fi

# systemd refuses to start what failed five times in ten seconds, as these two do with no settings.
systemctl reset-failed nut-server.service nut-monitor.service 2>/dev/null || true
# The driver reads its limit, upsd its users, upsmon its UPS; upsmon from now on at each start.
if systemctl cat nut-driver@.service >/dev/null 2>&1; then
    systemctl restart nut-driver-enumerator.service 2>/dev/null || true
    # A name systemd cannot take has a unit with another one: all the drivers, then.
    systemctl restart "nut-driver@$ups.service" 2>/dev/null || systemctl restart nut-driver.target
else
    systemctl restart nut-driver.service
fi
systemctl restart nut-server.service
systemctl enable nut-monitor.service
systemctl restart nut-monitor.service

# Whether upsd has the limit from the driver; with none, whether the driver heeds the UPS again.
limit_taken() {
    if [ -n "$limit_name" ]; then
        [ "$(upsc "$ups@$server" "${limit_name#override.}" 2>/dev/null)" = "$limit_value" ]
    else
        # A driver that is still starting says WAIT, and not yet all it goes by.
        upsc "$ups@$server" 2>/dev/null > "$work/vars" && grep '^ups\.status: ' "$work/vars" | grep -qv WAIT &&
            ! grep -q '^driver\.flag\.ignorelb: ' "$work/vars"
    fi
}

# upsmon is at work when that is so and upsmon has logged in.
tries=0
until limit_taken &&
    upsc -c "$ups@$server" 2>/dev/null | grep -q . && systemctl is-active --quiet nut-monitor.service; do
    tries=$((tries + 1))
    [ "$tries" -le 30 ] || fail "$text_not_yet"
    sleep 1
done
say "$text_done"
say "$text_undo $conf/*.before-ups-gui"
