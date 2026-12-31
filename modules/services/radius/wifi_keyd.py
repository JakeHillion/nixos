"""Holds the wifi password of each device, and tells FreeRADIUS about them.

The keys live in a state file that only this daemon writes. The CSV that
FreeRADIUS reads on every join is rendered from it. FreeRADIUS appends a line
to the reports file whenever the access point accounts for a device, which is
how a key's last use is known. A client sends one JSON request per connection
to the socket systemd passes in.
"""

import argparse
import fcntl
import json
import os
import re
import secrets
import select
import socket
import string
import time

# The first file descriptor systemd passes to a service
LISTEN_FD = 3

# How often to look for reports without being asked anything, in seconds, so
# that they don't pile up
POLL_INTERVAL = 3600


class Refused(Exception):
    pass


def replace(path, content):
    """The CSV is read on every join, so files are only ever swapped whole."""
    with open(f"{path}.new", "w") as file:
        file.write(content)
        file.flush()
        os.fsync(file.fileno())
    os.rename(f"{path}.new", path)


class Keys:
    def __init__(self, state, csv, reports, networks):
        self.state = state
        self.csv = csv
        self.reports = reports
        self.networks = networks
        try:
            with open(state) as file:
                self.keys = json.load(file)
        except FileNotFoundError:
            self.keys = {}
        self.render()

    def save(self):
        replace(self.state, json.dumps(self.keys, indent=2) + "\n")

    def identity(self, name):
        """What the access point knows a key by. Names can be reused, so the
        ID tells a key from earlier ones."""
        return f"{name}.{self.keys[name]['id']}"

    def render(self):
        lines = []
        for name, key in self.keys.items():
            vlan = self.networks[key["network"]]
            lines.append(f"{self.identity(name)},{key['password']},,{vlan}\n")
        replace(self.csv, "".join(lines))

    def take_reports(self):
        """FreeRADIUS starts a new file once the current one is renamed."""
        taken = f"{self.reports}.taken"
        # Left behind if the daemon stopped before it was done with it
        if os.path.exists(taken):
            self.read_reports(taken)
        try:
            os.rename(self.reports, taken)
        except FileNotFoundError:
            return
        self.read_reports(taken)

    def read_reports(self, path):
        with open(path, "r+", errors="replace") as file:
            # FreeRADIUS may have been about to write when the file was
            # renamed. It moves to the new file if it finds this one locked or
            # deleted, so it has to be deleted before it's unlocked.
            fcntl.lockf(file, fcntl.LOCK_EX)
            for line in file:
                self.report(line)
            self.save()
            os.unlink(path)

    def report(self, line):
        match = re.fullmatch(
            r"(?P<time>[0-9]{10})"
            r" (?P<identity>(?P<name>[a-z0-9-]+)\.[0-9a-f]+)\n",
            line,
        )
        if not match:
            return
        name = match["name"]
        if name not in self.keys or match["identity"] != self.identity(name):
            return
        key = self.keys[name]
        key["last_used"] = max(int(match["time"]), key.get("last_used", 0))

    def add(self, name, network):
        if not re.fullmatch(r"[a-z0-9-]+", name):
            raise Refused("names are lowercase letters, digits and hyphens")
        if network not in self.networks:
            raise Refused(f"no network called {network}")
        if name in self.keys:
            raise Refused(f"{name} already has a key")
        alphabet = string.ascii_letters + string.digits
        key = {
            "id": secrets.token_hex(4),
            # As much entropy as the 256-bit key WPA2 derives from it
            "password": "".join(secrets.choice(alphabet) for _ in range(43)),
            "network": network,
            "created": int(time.time()),
        }
        self.keys[name] = key
        self.save()
        self.render()
        return {"password": key["password"]}

    def remove(self, name):
        if name not in self.keys:
            raise Refused(f"no key called {name}")
        del self.keys[name]
        self.save()
        self.render()
        return {}

    def list(self):
        private = {"id", "password"}
        return {
            "keys": {
                name: {k: v for k, v in key.items() if k not in private}
                for name, key in self.keys.items()
            }
        }

    def handle(self, request):
        commands = {"add": self.add, "remove": self.remove, "list": self.list}
        try:
            return commands[request.pop("command")](**request)
        except Refused as error:
            return {"error": str(error)}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--state", required=True)
    parser.add_argument("--csv", required=True)
    parser.add_argument("--reports", required=True)
    parser.add_argument("networks", help="JSON file of VLANs by network name")
    args = parser.parse_args()

    with open(args.networks) as file:
        keys = Keys(args.state, args.csv, args.reports, json.load(file))

    listener = socket.socket(fileno=LISTEN_FD)

    while True:
        ready, _, _ = select.select([listener], [], [], POLL_INTERVAL)
        keys.take_reports()
        if not ready:
            continue
        connection, _ = listener.accept()
        with connection, connection.makefile("rw") as stream:
            reply = keys.handle(json.loads(stream.readline()))
            try:
                print(json.dumps(reply), file=stream, flush=True)
            except ConnectionError:
                pass


if __name__ == "__main__":
    main()
