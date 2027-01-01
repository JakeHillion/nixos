"""Manages the wifi passwords of devices, through wifi-keyd."""

import argparse
import json
import re
import socket
import sys
import time

SOCKET = "/run/wifi-keyd.sock"
UNITS = {"m": 60, "h": 3600, "d": 86400, "w": 604800}


def duration(text):
    parts = re.fullmatch(r"([1-9][0-9]*)([mhdw])", text)
    if not parts:
        raise argparse.ArgumentTypeError("use a duration such as 12h or 7d")
    return int(parts[1]) * UNITS[parts[2]]


def format_duration(seconds):
    unit = max(
        (unit for unit in UNITS if seconds % UNITS[unit] == 0), key=UNITS.get
    )
    return f"{seconds // UNITS[unit]}{unit}"


def call(request):
    with socket.socket(socket.AF_UNIX) as connection:
        connection.connect(SOCKET)
        with connection.makefile("rw") as stream:
            print(json.dumps(request), file=stream, flush=True)
            reply = stream.readline()
    if not reply:
        sys.exit("wifi-key: wifi-keyd failed, see its journal")
    reply = json.loads(reply)
    if "error" in reply:
        sys.exit(f"wifi-key: {reply['error']}")
    return reply


def date(timestamp):
    return time.strftime("%Y-%m-%d %H:%M", time.localtime(timestamp))


def format_expiry(key):
    parts = []
    if "expires" in key:
        parts.append(date(key["expires"]))
    if "expire_if_unused" in key:
        parts.append(f"{format_duration(key['expire_if_unused'])} unused")
    return " or ".join(parts) or "never"


def main():
    parser = argparse.ArgumentParser(prog="wifi-key", description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    add = commands.add_parser(
        "add", help="create a key, printing its password"
    )
    add.add_argument("name")
    add.add_argument("network")
    add.add_argument(
        "--expires",
        dest="lifetime",
        type=duration,
        metavar="DURATION",
        help="stop the key working after this long, such as 7d",
    )
    add.add_argument(
        "--expire-if-unused",
        type=duration,
        metavar="DURATION",
        help="delete the key once it goes unused for this long, such as 400d",
    )
    remove = commands.add_parser(
        "remove", help="delete a key, disconnecting its devices"
    )
    remove.add_argument("name")
    commands.add_parser("list", help="show every key")

    try:
        reply = call(vars(parser.parse_args()))
    except OSError as error:
        sys.exit(f"wifi-key: {SOCKET}: {error.strerror}")

    if "password" in reply:
        print(reply["password"])
    if "disconnected" in reply:
        count = reply["disconnected"]
        print(f"Disconnected {count} device{'' if count == 1 else 's'}")
        for mac in reply["failed"]:
            print(f"wifi-key: couldn't disconnect {mac}", file=sys.stderr)
    if "keys" in reply:
        rows = [("NAME", "NETWORK", "CREATED", "LAST USED", "EXPIRES")]
        for name, key in sorted(reply["keys"].items()):
            used = date(key["last_used"]) if "last_used" in key else "never"
            rows.append(
                (
                    name,
                    key["network"],
                    date(key["created"]),
                    used,
                    format_expiry(key),
                )
            )
        widths = [max(map(len, column)) for column in zip(*rows)]
        for row in rows:
            print("  ".join(map(str.ljust, row, widths)).rstrip())


if __name__ == "__main__":
    main()
