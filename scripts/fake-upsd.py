#!/usr/bin/env python3
"""A fake upsd, to try ups-gui with no UPS: a blackout, a battery that runs out, a driver that
goes silent, a server with no UPS, without unplugging anything.

It listens on this computer only and speaks the part of the NUT protocol ups-gui uses. Point
ups-gui at it in the settings (standalone, the port given here), then type a command and Enter:

  ol | ob | lb          on mains power, on battery, on battery and almost empty
  fsd                   NUT orders every computer of the UPS to shut down
  cal                   the UPS calibrates itself: on its battery, with the power there
  bypass | off          the UPS protects nothing
  rb | over             on mains power, with the battery to replace or too much load
  charge N              the charge of the battery, in percent
  runtime N             the runtime left, in seconds
  set NAME VALUE        any variable: set input.voltage 0
  stale | driver        every reading fails: stale data, driver not connected
  mute                  the server takes every connection and answers nothing
  fresh                 the readings come again
  none                  upsd has no UPS
  back                  upsd has its UPS again
  unwatched, watched    upsmon is not logged in to the UPS, as with a wrong password, or is again
  play                  a whole blackout by itself: power lost, battery down to almost empty,
                        power back; about a minute
  show                  the variables as they are
  quit

Usage: fake-upsd.py [--port 3493] [--name fake]
"""
import argparse
import socketserver
import sys
import threading
import time

STATE = {
    "lock": threading.Lock(),
    "name": "fake",
    "listed": True,
    "error": None,
    "mute": False,
    "watched": True,
    "vars": {
        "device.mfr": "ups-gui",
        "device.model": "Fake UPS 1000",
        "ups.status": "OL",
        "battery.charge": "100",
        "battery.runtime": "1800",
        "battery.voltage": "27.2",
        "input.voltage": "230.0",
        "output.voltage": "230.0",
        "ups.load": "20",
        "ups.realpower.nominal": "600",
    },
}


def put(**values):
    """Sets variables: the underscores of a name stand for its dots."""
    with STATE["lock"]:
        for key, value in values.items():
            STATE["vars"][key.replace("_", ".")] = str(value)


class Upsd(socketserver.StreamRequestHandler):
    """One connection of a client."""

    def handle(self):
        for raw in self.rfile:
            words = raw.decode("utf-8", "replace").split()
            with STATE["lock"]:
                name, listed, error = STATE["name"], STATE["listed"], STATE["error"]
                variables = dict(STATE["vars"])
                mute, watched = STATE["mute"], STATE["watched"]
            if mute:
                # The client gives up first; what it asks afterwards is asked on another connection.
                continue
            if words == ["LIST", "UPS"]:
                rows = f'UPS {name} "A fake UPS"\n' if listed else ""
                answer = f"BEGIN LIST UPS\n{rows}END LIST UPS\n"
            elif words[:2] == ["LIST", "VAR"] and len(words) == 3:
                if not listed or words[2] != name:
                    answer = "ERR UNKNOWN-UPS\n"
                elif error:
                    answer = f"ERR {error}\n"
                else:
                    rows = "".join(f'VAR {name} {key} "{value}"\n' for key, value in sorted(variables.items()))
                    answer = f"BEGIN LIST VAR {name}\n{rows}END LIST VAR {name}\n"
            elif words[:2] == ["LIST", "CLIENT"] and len(words) == 3:
                # The upsmon of this computer, if one runs, is taken for logged in.
                rows = f"CLIENT {name} 127.0.0.1\n" if watched else ""
                answer = f"BEGIN LIST CLIENT {name}\n{rows}END LIST CLIENT {name}\n"
            elif words == ["LOGOUT"]:
                self.wfile.write(b"OK Goodbye\n")
                return
            else:
                answer = "ERR UNKNOWN-COMMAND\n"
            self.wfile.write(answer.encode())


class Server(socketserver.ThreadingTCPServer):
    allow_reuse_address = True
    daemon_threads = True


def play():
    """A whole blackout: the power goes, the battery runs down to almost empty, the power is back."""
    print("play: power lost")
    put(ups_status="OB DISCHRG", input_voltage="0.0")
    for charge in range(95, 14, -5):
        time.sleep(3)
        put(battery_charge=charge, battery_runtime=charge * 12)
        if charge == 20:
            print("play: battery almost empty")
            put(ups_status="OB DISCHRG LB")
    time.sleep(6)
    print("play: power back")
    put(ups_status="OL CHRG", input_voltage="230.0", battery_runtime="1800")


def command(words):
    """Runs a command typed by the user; False to quit."""
    states = {"ol": "OL", "ob": "OB DISCHRG", "lb": "OB DISCHRG LB", "fsd": "FSD OB DISCHRG LB",
              "cal": "OB CAL DISCHRG", "bypass": "OL BYPASS", "off": "OFF", "rb": "OL RB", "over": "OL OVER"}
    powered = ("ol", "cal", "bypass", "rb", "over")
    match words:
        case [state] if state in states:
            put(ups_status=states[state], input_voltage="230.0" if state in powered else "0.0")
        case ["charge", value]:
            put(battery_charge=value)
        case ["runtime", value]:
            put(battery_runtime=value)
        case ["set", name, *value] if value:
            with STATE["lock"]:
                STATE["vars"][name] = " ".join(value)
        case ["stale"] | ["driver"]:
            with STATE["lock"]:
                STATE["error"] = "DATA-STALE" if words == ["stale"] else "DRIVER-NOT-CONNECTED"
        case ["watched" | "unwatched" as told]:
            with STATE["lock"]:
                STATE["watched"] = told == "watched"
        case ["mute"]:
            with STATE["lock"]:
                STATE["mute"] = True
        case ["fresh"]:
            with STATE["lock"]:
                STATE["error"], STATE["mute"] = None, False
        case ["none"] | ["back"]:
            with STATE["lock"]:
                STATE["listed"] = words == ["back"]
        case ["play"]:
            threading.Thread(target=play, daemon=True).start()
        case ["show"]:
            with STATE["lock"]:
                for key, value in sorted(STATE["vars"].items()):
                    print(f"  {key}: {value}")
        case ["quit"] | ["exit"]:
            return False
        case []:
            pass
        case _:
            print("not a command: see the top of this file for the list")
    return True


def main():
    parser = argparse.ArgumentParser(description="A fake upsd, to try ups-gui with no UPS.")
    parser.add_argument("--port", type=int, default=3493, help="the port to listen on (3493)")
    parser.add_argument("--name", default="fake", help="the name of the UPS (fake)")
    args = parser.parse_args()
    STATE["name"] = args.name
    with Server(("127.0.0.1", args.port), Upsd) as server:
        threading.Thread(target=server.serve_forever, daemon=True).start()
        print(f"fake upsd on localhost:{args.port}, UPS \"{args.name}\". Commands: ol ob lb fsd cal bypass off rb")
        print("over, charge N, runtime N, set NAME VALUE, stale, driver, mute, fresh, none, back, unwatched, watched, play, show, quit.")
        for line in sys.stdin:
            if not command(line.split()):
                break
        server.shutdown()


if __name__ == "__main__":
    main()
