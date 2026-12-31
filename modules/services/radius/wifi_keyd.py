"""Holds the wifi password of each device, and tells FreeRADIUS about them.

The keys live in a state file that only this daemon writes. The CSV that
FreeRADIUS reads on every join is rendered from it. FreeRADIUS appends a line
to the reports file whenever the access point accounts for a device, which is
how a key's last use and the devices connected with it are known. Once a key
is gone, the access point is asked to disconnect its devices. A client sends
one JSON request per connection to the socket systemd passes in.
"""

import argparse
import concurrent.futures
import fcntl
import json
import os
import re
import secrets
import select
import socket
import string
import subprocess
import threading
import time

# The first file descriptor systemd passes to a service
LISTEN_FD = 3

# How often to look for reports, in seconds. A device can rejoin with a deleted
# key while the access point remembers its password, so it's caught quickly.
POLL_INTERVAL = 1

# The access point reports each connected device every hour
REPORT_INTERVAL = 3600
# Long enough for every connected device to report, even if it misses one
REPORT_WINDOW = 3 * REPORT_INTERVAL


class Refused(Exception):
    pass


def replace(path, content):
    """The CSV is read on every join, so files are only ever swapped whole."""
    with open(f"{path}.new", "w") as file:
        file.write(content)
        file.flush()
        os.fsync(file.fileno())
    os.rename(f"{path}.new", path)


class AccessPoint:
    """Disconnects devices, with the Disconnect-Request of RFC 5176."""

    def __init__(self, freeradius, secret):
        self.command = [
            f"{freeradius}/bin/radclient",
            *("-d", f"{freeradius}/share/freeradius"),
            *("-x", "-r", "3", "-t", "2"),
        ]
        self.secret = secret

    def disconnect(self, session):
        """Returns whether it was connected, or None if that's not known."""
        # Most other attributes stop the access point finding the session.
        # Attr-32 is the NAS-Identifier, which only takes hex by its number.
        request = (
            f"Attr-32 = 0x{session['nas']}\n"
            f"Calling-Station-Id = \"{session['mac']}\"\n"
            f"Acct-Session-Id = \"{session['id']}\"\n"
        )
        # Only the path of the secret is visible to other users
        reader, writer = os.pipe()
        os.write(writer, self.secret.encode())
        os.close(writer)
        output = subprocess.run(
            [
                *self.command,
                *("-S", f"/dev/fd/{reader}"),
                *(f"{session['address']}:3799", "disconnect"),
            ],
            input=request,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
            pass_fds=[reader],
        ).stdout
        os.close(reader)

        cause = re.search(r"Error-Cause = (.+)", output)
        if "Received Disconnect-ACK" in output:
            connected, result = True, "disconnected"
        elif cause and cause[1] == "Session-Context-Not-Found":
            connected, result = False, "already gone"
        elif "Received Disconnect-NAK" in output:
            reason = cause[1] if cause else "no cause given"
            connected, result = None, f"not disconnected, refused: {reason}"
        else:
            connected, result = None, "not disconnected, no answer"
        print(
            f"Key {session['key']} on {session['mac']}: {result}", flush=True
        )
        return connected

    def disconnect_all(self, sessions):
        with concurrent.futures.ThreadPoolExecutor() as pool:
            results = list(pool.map(self.disconnect, sessions))
        return {
            "disconnected": results.count(True),
            "failed": [
                session["mac"]
                for session, connected in zip(sessions, results)
                if connected is None
            ],
        }


class Keys:
    def __init__(self, state, csv, reports, networks):
        self.state = state
        self.csv = csv
        self.reports = reports
        # The latest run of reports without a gap longer than the window
        self.first_report = self.last_report = 0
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
        """The expiry travels in the name, so FreeRADIUS can enforce it."""
        lines = []
        for name, key in self.keys.items():
            identity = self.identity(name)
            if "expires" in key:
                identity += f"@{key['expires']}"
            vlan = self.networks[key["network"]]
            lines.append(f"{identity},{key['password']},,{vlan}\n")
        replace(self.csv, "".join(lines))

    def delete(self, names):
        """Returns the sessions of the deleted keys, for disconnecting."""
        sessions = [
            {"key": name, "id": session_id, **session}
            for name in names
            for session_id, session in self.keys[name]
            .get("sessions", {})
            .items()
        ]
        for name in names:
            del self.keys[name]
        self.save()
        self.render()
        return sessions

    def take_reports(self):
        """Returns the sessions that use a key which no longer exists.

        FreeRADIUS starts a new file once the current one is renamed.
        """
        taken = f"{self.reports}.taken"
        strays = {}
        # Left behind if the daemon stopped before it was done with it
        if os.path.exists(taken):
            self.read_reports(taken, strays)
        try:
            os.rename(self.reports, taken)
        except FileNotFoundError:
            return list(strays.values())
        self.read_reports(taken, strays)
        return list(strays.values())

    def read_reports(self, path, strays):
        with open(path, "r+", errors="replace") as file:
            # FreeRADIUS may have been about to write when the file was
            # renamed. It moves to the new file if it finds this one locked or
            # deleted, so it has to be deleted before it's unlocked.
            fcntl.lockf(file, fcntl.LOCK_EX)
            for line in file:
                self.report(line, strays)
            self.forget_sessions()
            self.save()
            os.unlink(path)

    def report(self, line, strays):
        fields = re.fullmatch(
            r"(?P<time>[0-9]{10}) (?P<status>Start|Interim-Update|Stop)"
            r" (?P<address>[0-9.]+) (?P<mac>[0-9A-Fa-f:-]+)"
            r" (?P<id>[0-9A-Fa-f]+) (?P<nas>[0-9a-f]*)"
            r" (?P<identity>(?P<name>[a-z0-9-]+)(\.[0-9a-f]+)?)\n",
            line,
        )
        if not fields:
            return
        when = int(fields["time"])
        session_id = fields["id"]
        session = {field: fields[field] for field in ("address", "mac", "nas")}
        name = fields["name"]

        if name not in self.keys or fields["identity"] != self.identity(name):
            # The access point gives the address of a device it has no name for
            if name == re.sub("[:-]", "", session["mac"]).lower():
                return
            if fields["status"] == "Stop":
                strays.pop(session_id, None)
            else:
                strays[session_id] = {"key": name, "id": session_id, **session}
            return

        key = self.keys[name]
        sessions = key.setdefault("sessions", {})
        if fields["status"] == "Stop":
            sessions.pop(session_id, None)
        else:
            sessions[session_id] = {**session, "seen": when}
        key["last_used"] = max(when, key.get("last_used", 0))
        if when > self.last_report + REPORT_WINDOW:
            self.first_report = when
        self.last_report = max(when, self.last_report)

    def forget_sessions(self):
        """A session whose Stop was lost just goes quiet."""
        oldest = time.time() - REPORT_WINDOW
        for key in self.keys.values():
            key["sessions"] = {
                session_id: session
                for session_id, session in key.get("sessions", {}).items()
                if session["seen"] >= oldest
            }

    def unused(self, now):
        """Every key looks unused if the access point stops reporting, and
        still does just after it resumes."""
        if (
            self.last_report < now - REPORT_WINDOW
            or self.first_report > now - REPORT_WINDOW
        ):
            return []
        return [
            name
            for name, key in self.keys.items()
            if "expire_if_unused" in key
            and key.get("last_used", key["created"]) + key["expire_if_unused"]
            <= now
        ]

    def expire(self):
        now = time.time()
        expired = {
            name
            for name, key in self.keys.items()
            if "expires" in key and key["expires"] <= now
        }.union(self.unused(now))
        if not expired:
            return []
        sessions = self.delete(expired)
        for name in expired:
            print(f"Key {name} expired", flush=True)
        return sessions

    def add(self, name, network, lifetime=None, expire_if_unused=None):
        if not re.fullmatch(r"[a-z0-9-]+", name):
            raise Refused("names are lowercase letters, digits and hyphens")
        if network not in self.networks:
            raise Refused(f"no network called {network}")
        if name in self.keys:
            raise Refused(f"{name} already has a key")
        if expire_if_unused is not None and expire_if_unused <= REPORT_WINDOW:
            raise Refused(
                "use is only reported hourly, so a key can't expire after"
                f" {REPORT_WINDOW // 3600}h unused or less"
            )
        alphabet = string.ascii_letters + string.digits
        created = int(time.time())
        key = {
            "id": secrets.token_hex(4),
            # As much entropy as the 256-bit key WPA2 derives from it
            "password": "".join(secrets.choice(alphabet) for _ in range(43)),
            "network": network,
            "created": created,
        }
        if lifetime is not None:
            key["expires"] = created + lifetime
        if expire_if_unused is not None:
            key["expire_if_unused"] = expire_if_unused
        self.keys[name] = key
        self.save()
        self.render()
        return {"password": key["password"]}

    def remove(self, name):
        if name not in self.keys:
            raise Refused(f"no key called {name}")
        return {"sessions": self.delete([name])}

    def list(self):
        private = {"id", "password", "sessions"}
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


def respond(connection, reply, access_point):
    if "sessions" in reply:
        reply = access_point.disconnect_all(reply["sessions"])
    with connection, connection.makefile("w") as stream:
        try:
            print(json.dumps(reply), file=stream, flush=True)
        except ConnectionError:
            pass


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--state", required=True)
    parser.add_argument("--csv", required=True)
    parser.add_argument("--reports", required=True)
    parser.add_argument("--freeradius", required=True)
    parser.add_argument("networks", help="JSON file of VLANs by network name")
    args = parser.parse_args()

    with open(args.networks) as file:
        keys = Keys(args.state, args.csv, args.reports, json.load(file))
    access_point = AccessPoint(args.freeradius, os.environ["RADIUS_SECRET"])

    listener = socket.socket(fileno=LISTEN_FD)

    # The access point can take seconds to answer, or never do, so anything
    # that waits for it runs in a thread of its own
    while True:
        ready, _, _ = select.select([listener], [], [], POLL_INTERVAL)
        sessions = keys.take_reports() + keys.expire()
        if sessions:
            threading.Thread(
                target=access_point.disconnect_all, args=(sessions,)
            ).start()
        if not ready:
            continue
        connection, _ = listener.accept()
        with connection.makefile("r") as stream:
            reply = keys.handle(json.loads(stream.readline()))
        threading.Thread(
            target=respond, args=(connection, reply, access_point)
        ).start()


if __name__ == "__main__":
    main()
