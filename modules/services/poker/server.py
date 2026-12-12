"""Serves the poker night site, and passes all-in announcements from phones to the TV.

GET /events is a server-sent event stream; POST /api/allin or /api/out with
{"name": ...} sends an "allin" or "out" event to every open stream.
"""

import argparse
import functools
import json
import queue
import threading
import time
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer

# A burst of presses from one excited player is one announcement.
MIN_GAP = 3.0
MAX_NAME = 30

listeners = set()
listeners_lock = threading.Lock()
last_announcement = 0.0


def announce(event, name):
    global last_announcement
    with listeners_lock:
        now = time.monotonic()
        if now - last_announcement < MIN_GAP:
            return False
        last_announcement = now
        for q in listeners:
            q.put((event, name))
    return True


class Handler(SimpleHTTPRequestHandler):
    def end_headers(self):
        # The page changes while it is on screen, so never serve a stale copy.
        self.send_header("Cache-Control", "no-cache")
        super().end_headers()

    def send_header(self, keyword, value):
        # Every file in the Nix store is dated 1970, so a date can't tell two
        # versions apart; without one, browsers fetch the file again.
        if keyword.lower() != "last-modified":
            super().send_header(keyword, value)

    def do_GET(self):
        if self.path == "/events":
            self.stream_events()
            return
        del self.headers["If-Modified-Since"]
        super().do_GET()

    def do_POST(self):
        event = {"/api/allin": "allin", "/api/out": "out"}.get(self.path)
        if event is None:
            self.send_error(404)
            return
        try:
            length = min(int(self.headers.get("Content-Length", 0)), 1024)
            body = json.loads(self.rfile.read(length) or b"{}")
            name = str(body.get("name", "")).strip()[:MAX_NAME]
        except (ValueError, AttributeError):
            self.send_error(400)
            return
        sent = announce(event, name or "Someone")
        self.send_response(202 if sent else 429)
        self.send_header("Content-Length", "0")
        self.end_headers()

    def stream_events(self):
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.send_header("X-Accel-Buffering", "no")
        self.end_headers()
        q = queue.Queue()
        with listeners_lock:
            listeners.add(q)
        try:
            while True:
                try:
                    event, name = q.get(timeout=15)
                    payload = json.dumps({"name": name})
                    self.wfile.write(f"event: {event}\ndata: {payload}\n\n".encode())
                except queue.Empty:
                    self.wfile.write(b": ping\n\n")
                self.wfile.flush()
        except (BrokenPipeError, ConnectionResetError):
            pass
        finally:
            with listeners_lock:
                listeners.discard(q)

    def log_message(self, format, *args):
        pass


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--root", required=True)
    parser.add_argument("--host", required=True)
    parser.add_argument("--port", type=int, required=True)
    args = parser.parse_args()
    handler = functools.partial(Handler, directory=args.root)
    server = ThreadingHTTPServer((args.host, args.port), handler)
    server.daemon_threads = True
    server.serve_forever()


if __name__ == "__main__":
    main()
