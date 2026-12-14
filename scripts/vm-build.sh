#!/usr/bin/env bash
# Builds ups-gui in the development VM: nothing is installed or compiled on the host.
#
#   scripts/vm-build.sh deps    installs the compiler, Rust (rustup) and NUT in the VM (asks for sudo there)
#   scripts/vm-build.sh dummy   sets up a fake UPS in the VM (the dummy-ups driver) for the trials
#   scripts/vm-build.sh         copies the sources to the VM, runs the tests and builds
#   scripts/vm-build.sh run     builds, then starts the app in the graphical session of the VM
#
# SSH destination: the UPS_GUI_VM variable (user@ups-gui-vm, for example).
# More SSH options: the UPS_GUI_SSH_OPTS variable ("-i ~/.ssh/key -o IdentitiesOnly=yes", for example).
set -euo pipefail

VM="${UPS_GUI_VM:-ups-gui-vm}"
REMOTE_DIR="ups-gui"
HERE="$(cd "$(dirname "$0")/.." && pwd)"
read -r -a SSH_OPTS <<<"${UPS_GUI_SSH_OPTS:-}"
SSH=(ssh "${SSH_OPTS[@]}")
CARGO_ENV='[ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env";'

case "${1:-build}" in
deps)
    "${SSH[@]}" -t "$VM" 'sudo apt-get update && sudo apt-get install -y \
        build-essential pkg-config rsync curl ca-certificates nut-server nut-client \
        lld qt6-base-dev qt6-declarative-dev qt6-declarative-dev-tools \
        qml6-module-org-kde-kirigami qml6-module-org-kde-desktop qml6-module-qtquick-controls \
        qml6-module-qtquick-layouts qml6-module-qtquick-window qml6-module-qtquick-templates \
        libgtk-4-dev libadwaita-1-dev \
        && { command -v cargo >/dev/null || [ -x "$HOME/.cargo/bin/cargo" ] || curl --proto "=https" --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal; }'
    ;;
dummy)
    "${SSH[@]}" -t "$VM" 'set -e
sudo tee /etc/nut/dummy.dev >/dev/null <<EOF
device.mfr: Dummy
device.model: Trial UPS
ups.status: OL CHRG
battery.charge: 87
battery.runtime: 1260
battery.voltage: 13.6
input.voltage: 229.4
input.frequency: 50.0
output.voltage: 230.1
ups.load: 23
ups.temperature: 31.5
EOF
sudo tee /etc/nut/ups.conf >/dev/null <<EOF
[dummy]
    driver = dummy-ups
    port = dummy.dev
    desc = "Trial UPS"
EOF
echo "MODE=standalone" | sudo tee /etc/nut/nut.conf >/dev/null
sudo upsdrvctl stop 2>/dev/null || true
sudo upsdrvctl start
sudo systemctl restart nut-server
upsc dummy@localhost'
    echo
    echo "To simulate a blackout in the VM:  sudo sed -i 's/^ups.status:.*/ups.status: OB DISCHRG/' /etc/nut/dummy.dev"
    ;;
build | run)
    rsync -a --delete -e "${SSH[*]}" --exclude target --exclude .git "$HERE/" "$VM:$REMOTE_DIR/"
    "${SSH[@]}" "$VM" "$CARGO_ENV cd $REMOTE_DIR && cargo test && cargo build --release"
    echo "Programs in the VM: ~/$REMOTE_DIR/target/release/ups-gui and its windows, ups-gui-kde and ups-gui-gnome"
    if [ "${1:-build}" = run ]; then
        # Uses the graphical session already open in the VM.
        "${SSH[@]}" "$VM" "export XDG_RUNTIME_DIR=/run/user/\$(id -u); export WAYLAND_DISPLAY=\${WAYLAND_DISPLAY:-wayland-0}; export DISPLAY=\${DISPLAY:-:0}; \
            export DBUS_SESSION_BUS_ADDRESS=unix:path=\$XDG_RUNTIME_DIR/bus; $REMOTE_DIR/target/release/ups-gui"
    fi
    ;;
*)
    sed -n '2,11p' "$0"
    exit 2
    ;;
esac
