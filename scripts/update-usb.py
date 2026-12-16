#!/usr/bin/env python3
"""Writes data/usb.tsv, the USB ids of the UPSes NUT knows and the driver of each, from the udev
rules NUT installs, which are made from the sources of its drivers.

Usage: scripts/update-usb.py [RULES]

RULES is /usr/lib/udev/rules.d/62-nut-usbups.rules unless given. It only reads and writes text.
"""

import pathlib
import re
import sys

RULES = "/usr/lib/udev/rules.d/62-nut-usbups.rules"
OUT = pathlib.Path(__file__).resolve().parent.parent / "data" / "usb.tsv"

# The boards of Arduino, which a driver knows for the UPSes people make with them: one that is
# plugged in is seldom a UPS.
NOT_A_UPS = {"2341", "2a03"}

# Where the first driver of the rules is not the one to start with: apc_modbus needs a library
# few distributions build it with, and usbhid-ups reads the same UPS.
BETTER = {"051d:0003": "usbhid-ups"}


# ---------------------------
#   main
# ---------------------------
def main():
    """Reads the rules and writes the table."""
    path = pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else RULES)
    rows = {}
    driver = ""
    for line in path.read_text(encoding="utf-8").splitlines():
        # The comment above each rule ends with the driver: "#  various models  - usbhid-ups".
        if found := re.fullmatch(r"#.*\s-\s+([a-z0-9_-]+)", line):
            driver = found[1]
        elif found := re.match(r'ATTR\{idVendor\}=="([0-9a-f]{4})", ATTR\{idProduct\}=="([0-9a-f]{4})"', line):
            usb = f"{found[1]}:{found[2]}"
            if driver and found[1] not in NOT_A_UPS:
                rows[usb] = BETTER.get(usb, driver)
            driver = ""
    lines = [
        "# The USB ids of the UPSes NUT knows, written by scripts/update-usb.py: do not edit by hand.",
        "# From the udev rules of Network UPS Tools (https://networkupstools.org, GPL-2.0-or-later).",
        "# vendor:product\tdriver",
    ]
    lines += [f"{usb}\t{driver}" for usb, driver in sorted(rows.items())]
    OUT.write_text("\n".join(lines) + "\n", encoding="utf-8")
    print(f"{OUT}: {len(rows)} ids")


if __name__ == "__main__":
    main()
