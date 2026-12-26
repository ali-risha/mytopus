"""How the page and the program prove to each other who they are, without ever sending the key.

The real ones are ui/app/bridge.js and crates/cli/src/page.rs.
"""

import hashlib
import hmac
import http.client
import json
import secrets


def digest(data):
    return hashlib.sha256(data).hexdigest()


def prove(secret, *lines):
    return hmac.new(secret.encode(), "\n".join(lines).encode(), hashlib.sha256).hexdigest()


def key_from(code, value):
    return prove(code, "key", value)


class Caller:
    """Asks a program like the page does, for tests without a browser. `address` is what the program opens in the browser."""

    def __init__(self, address):
        self.origin, code = address.split("/#code=")
        self.host = self.origin.removeprefix("http://")
        value = secrets.token_hex(32)
        assert self.send(code, "/key", b"", value) == (200, b"")
        self.key = key_from(code, value)

    def send(self, secret, path, body, value=None):
        """The status and the body of an answer that is proven."""
        value = value or secrets.token_hex(32)
        hashed = digest(body)
        headers = {
            "Host": self.host,
            "Origin": self.origin,
            "Content-Type": "application/json",
            "X-Mytopus-Value": value,
            "X-Mytopus-Body": hashed,
            "X-Mytopus-Proof": prove(secret, "request", value, path, hashed),
        }
        name, port = self.host.rsplit(":", 1)
        connection = http.client.HTTPConnection("127.0.0.1" if name.endswith(".localhost") else name, int(port), timeout=60)
        try:
            connection.request("POST", path, body, headers)
            answer = connection.getresponse()
            data = answer.read()
        finally:
            connection.close()
        proof = prove(secret, "answer", value, str(answer.status), digest(data))
        assert answer.headers["X-Mytopus-Proof"] == proof, f"The answer {answer.status} to {path} is not proven."
        return answer.status, data

    def call(self, method, params):
        """Whether it worked, and the answer or the problem."""
        status, data = self.send(self.key, f"/api/{method}", json.dumps(params).encode())
        return status == 200, json.loads(data)
