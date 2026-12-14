#!/usr/bin/env python3
"""Writes data/models.tsv, the table of UPS models ups-gui embeds, from the two public lists of
Network UPS Tools:

  - the hardware compatibility list (data/driver.list.in of the NUT sources): maker, model,
    driver and support level of every device NUT supports;
  - the devices dumps library (the nut-ddl repository): what real devices reported, of which the
    table keeps what tells one model from another and what a UPS may fail to report itself.

Usage: scripts/update-db.py [--hcl FILE] [--ddl DIR]

Without its options it downloads both (git and curl) into a temporary folder. It only reads and
writes text: nothing is installed or compiled.
"""

import argparse
import datetime
import pathlib
import re
import subprocess
import tempfile

HCL_URL = "https://raw.githubusercontent.com/networkupstools/nut/master/data/driver.list.in"
DDL_URL = "https://github.com/networkupstools/nut-ddl.git"
OUT = pathlib.Path(__file__).resolve().parent.parent / "data" / "models.tsv"

# The smallest nominal power, in VA or W, taken for one.
MIN_POWER = 100

# What a runtime sample must lie within to be kept: seconds of runtime, percent of load and of charge.
MIN_RUNTIME, MAX_RUNTIME, MIN_LOAD, MIN_CHARGE = 60, 4 * 3600, 5, 50

# The columns of a runtime sample.
SAMPLE = ("runtime_s", "load_pct", "charge_pct")

# The columns of the table, and the NUT variable each comes from in a dump.
COLUMNS = [
    ("manufacturer", None),
    ("model", None),
    ("driver", None),
    ("level", None),
    ("vendorid", "ups.vendorid"),
    ("productid", "ups.productid"),
    ("power_va", "ups.power.nominal"),
    ("power_w", "ups.realpower.nominal"),
    ("battery_v", "battery.voltage.nominal"),
    ("current_a", "output.current.nominal"),
    ("firmware", "ups.firmware.aux"),
    ("runtime_s", "battery.runtime"),
    ("load_pct", "ups.load"),
    ("charge_pct", "battery.charge"),
]


# ---------------------------
#   clean
# ---------------------------
def clean(text):
    """One field of the table: no tabs, no control characters, no spaces at the ends."""
    return re.sub(r"[\x00-\x1f\x7f]+", " ", text).strip()


# ---------------------------
#   key
# ---------------------------
def key(manufacturer, model):
    """What two spellings of one model have in common: its letters and digits."""
    return re.sub(r"[^a-z0-9]", "", (manufacturer + model).lower())


# ---------------------------
#   read_hcl
# ---------------------------
def read_hcl(path):
    """The UPSes of the compatibility list: (manufacturer, model, driver, level)."""
    rows = []
    for line in path.read_text(encoding="utf-8", errors="replace").splitlines():
        if line.startswith("#"):
            continue
        fields = re.findall(r'"([^"]*)"', line.split(" #")[0])
        if len(fields) != 6 or fields[1] != "ups":
            continue
        manufacturer, _, level, model, _, driver = (clean(f) for f in fields)
        if manufacturer and model:
            rows.append((manufacturer, model, driver, level))
    return rows


# ---------------------------
#   read_dump
# ---------------------------
def read_dump(path):
    """The variables of one dump, without the comments its lines may end with."""
    variables = {}
    for line in path.read_text(encoding="utf-8", errors="replace").splitlines():
        if line.startswith("#") or ":" not in line:
            continue
        name, value = line.split(":", 1)
        variables[name.strip()] = clean(value.split("\t#")[0].split(" #")[0])
    return variables


# ---------------------------
#   number
# ---------------------------
def number(text):
    """A value of a dump if it is a plain positive number, else nothing."""
    return text if re.fullmatch(r"[0-9]+(\.[0-9]+)?", text) and float(text) > 0 else ""


# ---------------------------
#   read_ddl
# ---------------------------
def read_ddl(folder):
    """One row per model and driver of the dumps library; a later dump completes an earlier one."""
    rows = {}
    for path in sorted(folder.glob("*/*.dev")):
        parts = path.stem.split("__")
        if len(parts) < 4:
            continue
        manufacturer, model, driver = (clean(p.replace("_", " ")) for p in parts[:3])
        variables = read_dump(path)
        if variables.get("device.type", "ups") != "ups":
            continue
        row = rows.setdefault((key(manufacturer, model), driver), {})
        row.update(manufacturer=manufacturer, model=model, driver=parts[2])
        for column, variable in COLUMNS:
            if variable is None:
                continue
            value = variables.get(variable, "")
            if column in SAMPLE:
                continue
            if column in ("vendorid", "productid"):
                value = value.lower() if re.fullmatch(r"[0-9a-fA-F]{4}", value) else ""
            elif column != "firmware":
                value = number(value)
            if value:
                row[column] = value
        # Some devices report a nominal power of a few units: not a power in VA or W.
        for column in ("power_va", "power_w"):
            if column in row and float(row[column]) < MIN_POWER:
                del row[column]
        # A runtime says something only with the load and the charge it was read at: the three
        # are taken together from one dump, and only where they are believable.
        texts = [number(variables.get(dict(COLUMNS)[c], "")) for c in SAMPLE]
        sample = [float(text or 0) for text in texts]
        if MIN_RUNTIME <= sample[0] <= MAX_RUNTIME and MIN_LOAD <= sample[1] <= 100 and MIN_CHARGE <= sample[2] <= 100:
            row.update(zip(SAMPLE, texts))
    return rows


# ---------------------------
#   main
# ---------------------------
def main():
    """Reads both lists and writes the table."""
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--hcl", type=pathlib.Path, help="a copy of driver.list or driver.list.in")
    parser.add_argument("--ddl", type=pathlib.Path, help="a checkout of the nut-ddl repository")
    args = parser.parse_args()

    with tempfile.TemporaryDirectory() as tmp:
        tmp = pathlib.Path(tmp)
        hcl = args.hcl
        if hcl is None:
            hcl = tmp / "driver.list.in"
            subprocess.run(["curl", "-fsSL", "-o", str(hcl), HCL_URL], check=True)
        ddl = args.ddl
        if ddl is None:
            ddl = tmp / "nut-ddl"
            subprocess.run(["git", "clone", "-q", "--depth", "1", DDL_URL, str(ddl)], check=True)
        commit = subprocess.run(
            ["git", "-C", str(ddl), "log", "-1", "--format=%h %cs"], check=True, capture_output=True, text=True
        ).stdout.strip()

        dumps = read_ddl(ddl)
        seen = {k for k, _ in dumps}
        levels = {}
        listed = []
        for manufacturer, model, driver, level in read_hcl(hcl):
            k = key(manufacturer, model)
            levels[k] = level
            if k not in seen:
                listed.append(dict(manufacturer=manufacturer, model=model, driver=driver, level=level))
        for (k, _), row in dumps.items():
            row["level"] = levels.get(k, "")

    rows = sorted(
        list(dumps.values()) + listed, key=lambda r: (r["manufacturer"].lower(), r["model"].lower(), r["driver"])
    )
    names = [column for column, _ in COLUMNS]
    lines = [
        "# The UPS models ups-gui knows, written by scripts/update-db.py: do not edit by hand.",
        "# From Network UPS Tools (https://networkupstools.org, GPL-2.0-or-later): the hardware",
        "# compatibility list and the devices dumps library, whose values users reported.",
        f"# Taken on {datetime.date.today().isoformat()}; nut-ddl at {commit}.",
        "# " + "\t".join(names),
    ]
    lines += ["\t".join(row.get(name, "") for name in names) for row in rows]
    OUT.write_text("\n".join(lines) + "\n", encoding="utf-8")
    print(f"{OUT}: {len(rows)} models, {len(dumps)} of them with a dump")


if __name__ == "__main__":
    main()
