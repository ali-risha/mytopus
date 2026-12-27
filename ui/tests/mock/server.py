"""Serves ui/app with the exact policy of the real program, and answers its requests with a pretend program."""

import hmac
import json
import secrets
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

from .program import Problem
from .proof import digest, key_from, prove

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
    secret = None  # with which the request was proven, so that the answer is too

    def answer(self, status, content_type, body):
        self.send_response(status)
        self.send_header("Content-Type", content_type)
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Content-Security-Policy", self.server.policy)
        self.send_header("X-Content-Type-Options", "nosniff")
        self.send_header("Referrer-Policy", "no-referrer")
        self.send_header("Cache-Control", "no-store")
        if self.secret:
            proof = prove(self.secret, "answer", self.headers["X-Mytopus-Value"], str(status), digest(body))
            self.send_header("X-Mytopus-Proof", proof)
        self.end_headers()
        self.wfile.write(body)

    def answer_json(self, status, value):
        self.answer(status, "application/json", json.dumps(value, ensure_ascii=False).encode())

    def refuse(self, status):
        """Like the real program: only a number for everybody who has no business here."""
        self.server.refused.append((status, self.path))
        self.answer(status, "text/plain", b"")

    def do_GET(self):
        self.secret = None
        path = self.path.split("?")[0]
        path = "/index.html" if path == "/" else path
        if path in self.server.extra:
            return self.answer(200, TYPES[Path(path).suffix], self.server.extra[path].encode())
        file = (APP / path.lstrip("/")).resolve()
        if APP not in file.parents or not file.is_file() or file.suffix not in TYPES:
            return self.refuse(404)
        return self.answer(200, TYPES[file.suffix], file.read_bytes())

    def do_POST(self):
        self.secret = None
        size = int(self.headers.get("Content-Length", "0"))
        if size > MAX_REQUEST:
            self.close_connection = True
            return self.refuse(413)
        body = self.rfile.read(size)
        if len(body) < size:
            # The page went away while it was still sending, for example because it is loaded again.
            self.close_connection = True
            return None
        if self.server.is_silent:
            self.close_connection = True
            return None
        if self.server.is_desktop and self.path.startswith("/desktop/"):
            return self.ask(self.path.removeprefix("/desktop/"), body)
        self.secret = self.server.whose(self.path, self.headers)
        if self.secret is None:
            return self.refuse(401)
        if self.headers.get("Content-Type") != "application/json":
            return self.refuse(415)
        if self.headers["X-Mytopus-Body"] != digest(body):
            return self.refuse(400)
        if self.path in ("/key", "/hello"):
            return self.answer(200, "text/plain", b"")
        if not self.path.startswith("/api/"):
            return self.refuse(404)
        return self.ask(self.path.removeprefix("/api/"), body)

    def ask(self, method, body):
        try:
            answer = self.server.program.call(method, json.loads(body))
        except Problem as problem:
            return self.answer_json(500 if problem.body["code"] == "internal" else 400, problem.body)
        return self.answer_json(200, answer)

    def log_message(self, *args):
        """Quiet: the tests look at `program.calls` instead."""


class Server(ThreadingHTTPServer):
    daemon_threads = True

    def __init__(self, program, port=0, host="127.0.0.1", handler=Handler):
        super().__init__((host, port), handler)
        self.origin = f"http://{host}:{self.server_port}"
        self.program = program
        self.policy = POLICY
        self.extra = {}  # further files for tests: path to text
        self.is_silent = False  # True: the program answers nothing any more, as if it was closed
        self.is_desktop = False  # True: the page is the one of the desktop app, which needs no proofs
        self.refused = []  # what was not for this program: (status, path)
        self.code = None  # of the newest address, until it was used
        self.keys = []

    @property
    def address(self):
        """What the real program opens in the browser. A new one each time, and it works once."""
        self.code = secrets.token_hex(16)
        return f"{self.origin}/#code={self.code}"

    def whose(self, path, headers):
        """The secret with which a request is proven, or None."""
        value, body, proof = (headers.get(f"X-Mytopus-{name}", "") for name in ("Value", "Body", "Proof"))
        for secret in [self.code] if path == "/key" else self.keys:
            if secret and hmac.compare_digest(prove(secret, "request", value, path, body), proof):
                if path == "/key":
                    self.code = None
                    self.keys.append(key_from(secret, value))
                return secret
        return None

    def handle_error(self, request, client_address):
        """A page that is closed in the middle of an answer is no problem."""

    def __enter__(self):
        threading.Thread(target=self.serve_forever, args=(0.02,), daemon=True).start()
        return self

    def __exit__(self, *args):
        self.shutdown()
        self.server_close()
