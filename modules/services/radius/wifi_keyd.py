"""Holds the wifi password of each device, and tells FreeRADIUS about them.

The keys live in a state file that only this daemon writes. The CSV that
FreeRADIUS reads on every join is rendered from it. A client sends one JSON
request per connection to the socket systemd passes in.
"""

import argparse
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
    def __init__(self, state, csv, networks):
        self.state = state
        self.csv = csv
        self.networks = networks
        try:
            with open(state) as file:
                self.keys = json.load(file)
        except FileNotFoundError:
            self.keys = {}
        self.render()

    def save(self):
        replace(self.state, json.dumps(self.keys, indent=2) + "\n")
        self.render()

    def render(self):
        """The expiry travels in the name, so FreeRADIUS can enforce it."""
        lines = []
        for name, key in self.keys.items():
            identity = f"{name}@{key['expires']}" if "expires" in key else name
            vlan = self.networks[key["network"]]
            lines.append(f"{identity},{key['password']},,{vlan}\n")
        replace(self.csv, "".join(lines))

    def next_expiry(self):
        return min(
            (key["expires"] for key in self.keys.values() if "expires" in key),
            default=None,
        )

    def expire(self):
        now = time.time()
        expired = [
            name
            for name, key in self.keys.items()
            if "expires" in key and key["expires"] <= now
        ]
        if not expired:
            return
        for name in expired:
            del self.keys[name]
        self.save()
        for name in expired:
            print(f"Key {name} expired", flush=True)

    def add(self, name, network, lifetime=None):
        if not re.fullmatch(r"[a-z0-9-]+", name):
            raise Refused("names are lowercase letters, digits and hyphens")
        if network not in self.networks:
            raise Refused(f"no network called {network}")
        if name in self.keys:
            raise Refused(f"{name} already has a key")
        alphabet = string.ascii_letters + string.digits
        created = int(time.time())
        key = {
            # As much entropy as the 256-bit key WPA2 derives from it
            "password": "".join(secrets.choice(alphabet) for _ in range(43)),
            "network": network,
            "created": created,
        }
        if lifetime is not None:
            key["expires"] = created + lifetime
        self.keys[name] = key
        self.save()
        return {"password": key["password"]}

    def remove(self, name):
        if name not in self.keys:
            raise Refused(f"no key called {name}")
        del self.keys[name]
        self.save()
        return {}

    def list(self):
        return {
            "keys": {
                name: {k: v for k, v in key.items() if k != "password"}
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
    parser.add_argument("networks", help="JSON file of VLANs by network name")
    args = parser.parse_args()

    with open(args.networks) as file:
        keys = Keys(args.state, args.csv, json.load(file))

    listener = socket.socket(fileno=LISTEN_FD)
    # Follows the wall clock, which can be corrected long after boot
    timer = os.timerfd_create(time.CLOCK_REALTIME)

    while True:
        keys.expire()
        # An initial time of zero disarms the timer
        os.timerfd_settime(
            timer,
            flags=os.TFD_TIMER_ABSTIME,
            initial=keys.next_expiry() or 0,
        )
        ready, _, _ = select.select([listener, timer], [], [])
        if listener not in ready:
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
