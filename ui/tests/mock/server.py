"""Serves ui/app with the exact policy of the real program, and answers its requests with a pretend program."""

import hmac
import json
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

from .program import Problem

APP = Path(__file__).resolve().parents[2] / "app"
POLICY = (
    "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:; "
    "connect-src 'self' ipc: http://ipc.localhost; base-uri 'none'; form-action 'none'; frame-ancestors 'none'"
)
TYPES = {
    ".html": "text/html; charset=utf-8",
    ".js": "text/javascript; charset=utf-8",
    ".css": "text/css; charset=utf-8",
    ".svg": "image/svg+xml; charset=utf-8",
}
MAX_REQUEST = 16 << 20


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def answer(self, status, content_type, body):
        self.send_response(status)
        self.send_header("Content-Type", content_type)
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Content-Security-Policy", self.server.policy)
        self.send_header("X-Content-Type-Options", "nosniff")
        self.send_header("Referrer-Policy", "no-referrer")
        self.send_header("Cache-Control", "no-store")
        self.end_headers()
        self.wfile.write(body)

    def answer_json(self, status, value):
        self.answer(status, "application/json", json.dumps(value, ensure_ascii=False).encode())

    def refuse(self, status):
        """Like the real program: only a number for everybody who has no business here."""
        self.server.refused.append((status, self.path))
        self.answer(status, "text/plain", b"")

    def do_GET(self):
        path = self.path.split("?")[0]
        path = "/index.html" if path == "/" else path
        if path in self.server.extra:
            return self.answer(200, TYPES[Path(path).suffix], self.server.extra[path].encode())
        file = (APP / path.lstrip("/")).resolve()
        if APP not in file.parents or not file.is_file() or file.suffix not in TYPES:
            return self.refuse(404)
        return self.answer(200, TYPES[file.suffix], file.read_bytes())

    def do_POST(self):
        size = int(self.headers.get("Content-Length", "0"))
        if size > MAX_REQUEST:
            self.close_connection = True
            return self.refuse(413)
        body = self.rfile.read(size)
        if self.server.is_silent:
            self.close_connection = True
            return None
        program = self.server.program
        if not self.path.startswith("/api/"):
            return self.refuse(405)
        if not hmac.compare_digest(self.headers.get("X-Mytopus-Token", ""), program.token):
            return self.refuse(401)
        if self.headers.get("Content-Type") != "application/json":
            return self.refuse(415)
        try:
            answer = program.call(self.path.removeprefix("/api/"), json.loads(body))
        except Problem as problem:
            return self.answer_json(500 if problem.body["code"] == "internal" else 400, problem.body)
        return self.answer_json(200, answer)

    def log_message(self, *args):
        """Quiet: the tests look at `program.calls` instead."""


class Server(ThreadingHTTPServer):
    daemon_threads = True

    def __init__(self, program, port=0):
        super().__init__(("127.0.0.1", port), Handler)
        self.program = program
        self.policy = POLICY
        self.extra = {}  # further files for tests: path to text
        self.is_silent = False  # True: the program answers nothing any more, as if it was closed
        self.refused = []  # what was not for this program: (status, path)

    @property
    def origin(self):
        return f"http://127.0.0.1:{self.server_port}"

    @property
    def address(self):
        """What the real program opens in the browser."""
        return f"{self.origin}/#token={self.program.token}"

    def handle_error(self, request, client_address):
        """A page that is closed in the middle of an answer is no problem."""

    def __enter__(self):
        threading.Thread(target=self.serve_forever, args=(0.02,), daemon=True).start()
        return self

    def __exit__(self, *args):
        self.shutdown()
        self.server_close()
