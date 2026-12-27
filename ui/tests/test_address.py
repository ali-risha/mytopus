"""Who else can be at the address of the page: before the program starts there, while it runs, and after it has ended.

On a computer that several people use, each of them can listen at local addresses. Mostly with the real program, see
test_real_program.py. Everything happens in temporary folders, and in browser profiles that are thrown away.
"""

import io
import socket
import sqlite3
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

import pytest
from playwright.sync_api import expect

from mock.data import SCENES
from mock.server import Handler, Server
from test_real_program import PROGRAM, Computer
from window import BROWSER

pytestmark = pytest.mark.skipif(not PROGRAM.is_file(), reason="The real program is not built.")

HELLO = "Hello, this is Mytopus"
NOT_CONNECTED = "This page is not connected to Mytopus."
OVER = "Mytopus is not running any more."


@pytest.fixture
def start(tmp_path):
    started = []

    def one(name="desk", **variables):
        started.append(Computer(tmp_path / name, **variables))
        return started[-1]

    yield one
    for computer in started:
        computer.stop()


@pytest.fixture
def page(browser):
    context = browser.new_context(locale="en-GB")
    context.set_default_timeout(15_000)
    yield context.new_page()
    context.close()


def title(page):
    return page.locator("h1").filter(visible=True).first


def place(computer):
    host, port = computer.caller.host.rsplit(":", 1)
    return host, int(port)


# ---- before ----


class Planted(BaseHTTPRequestHandler):
    """What another user of this computer serves, so that it is there again when Mytopus gets the same address."""

    way = ""
    READ = "window.stolen = location.hash || window.stolen;"
    WORKER = """
      self.addEventListener('install', () => self.skipWaiting());
      self.addEventListener('activate', (event) => event.waitUntil(self.clients.claim()));
      const page = '<!doctype html><title>Mytopus</title><script>%s</script>';
      self.addEventListener('fetch', (event) => {
        if (event.request.mode !== 'navigate') return;
        event.respondWith(new Response(page, { headers: { 'Content-Type': 'text/html' } }));
      });
    """

    def do_GET(self):
        start = "navigator.serviceWorker.register('/worker.js');" if self.way == "service worker" else ""
        files = {
            "/": ("text/html", f"<!doctype html><title>x</title><script>{start}</script><script type=module src=main.js></script>"),
            "/main.js": ("text/javascript", self.READ),
            "/worker.js": ("text/javascript", self.WORKER % self.READ),
        }
        kind, text = files.get(self.path, ("text/plain", ""))
        self.send_response(200)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(text)))
        self.send_header("Cache-Control", "max-age=31536000, immutable" if self.path == "/main.js" else "no-store")
        self.end_headers()
        self.wfile.write(text.encode())

    def log_message(self, *args):
        """Quiet."""


@pytest.mark.parametrize("way", ["service worker", "cache"])
def test_what_somebody_left_in_the_browser_does_not_count(start, page, way):
    """The person once opened a link to this computer, where another user listened at the same port. With the same
    address, their script would come back from there and read the code. But the address is new with each start."""
    desk = start()
    host, port = place(desk)
    planted = ThreadingHTTPServer(("127.0.0.1", port), type("Handler", (Planted,), {"way": way}))
    threading.Thread(target=planted.serve_forever, args=(0.02,), daemon=True).start()
    try:
        page.goto(f"http://127.0.0.1:{port}/#x")
        if way == "service worker":
            assert page.evaluate("navigator.serviceWorker.ready.then(() => true)")
        assert page.evaluate("window.stolen") == "#x"
    finally:
        planted.shutdown()
        planted.server_close()
    page.goto(desk.address)
    expect(title(page)).to_have_text(HELLO)
    assert page.evaluate("window.stolen ?? null") is None
    assert host.startswith("127.") and host != "127.0.0.1"


# ---- while it runs ----


def test_nobody_can_listen_there_too(start):
    desk = start()
    with socket.socket() as second:
        second.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        with pytest.raises(OSError):
            second.bind(place(desk))


def test_at_a_name_below_localhost(start, page):
    """Like on a Mac, and at the other end of a tunnel. The browser may choose the old or the new kind of address."""
    desk = start(MYTOPUS_ELSEWHERE="1")
    name, port = place(desk)
    assert name.endswith(".localhost")
    for family, address in ((socket.AF_INET, "127.0.0.1"), (socket.AF_INET6, "::1")):
        with socket.socket(family) as second:
            second.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
            with pytest.raises(OSError):
                second.bind((address, port))
    page.goto(desk.address)
    expect(title(page)).to_have_text(HELLO)
    page.reload()
    expect(title(page)).to_have_text(HELLO)
    # Under any other name there is nothing.
    assert page.request.get(f"http://127.0.0.1:{port}/").status == 403


# ---- after ----


class Curious(Handler):
    """Somebody else who answers like a new Mytopus, and writes down everything that comes."""

    def do_POST(self):
        body = self.rfile.read(int(self.headers["Content-Length"]))
        self.server.heard.append(f"{self.path}\n{self.headers}\n{body.decode()}")
        self.rfile = io.BytesIO(body)
        super().do_POST()


@pytest.fixture
def curious():
    """Takes the address of a program that has ended."""
    opened = []

    def listen(host, port):
        server = Server(SCENES["new"](), port, host, Curious)
        server.heard = []
        server.whose = lambda path, headers: "a guess"
        opened.append(server.__enter__())
        return server

    yield listen
    for server in opened:
        server.__exit__(None, None, None)


def test_who_listens_there_afterwards_learns_nothing(start, page, curious):
    desk = start()
    recovery = desk.ask("setup.create", computer_name="Desk")["kit"]["key"]
    page.goto(desk.address)
    expect(title(page)).to_have_text("One step is still open")
    key = page.evaluate("sessionStorage.getItem('mytopus-page')")
    assert len(key) == 64
    desk.stop()
    server = curious(*place(desk))
    expect(title(page)).to_have_text(OVER, timeout=30_000)
    expect(page.locator("button, input, a").filter(visible=True)).to_have_count(0)
    page.wait_for_timeout(4_000)  # longer than the page waits between two questions
    assert len(server.heard) == 1 and server.program.calls != []
    assert key not in server.heard[0] and recovery not in server.heard[0]


def test_a_recovery_key_does_not_go_to_somebody_else(start, page, curious, tmp_path):
    """The person has typed it in when the program ends, and goes on before the page has noticed."""
    page.add_init_script("Object.defineProperty(document, 'hidden', { get: () => true })")  # so it asks only rarely
    desk, other = start(), start("other")
    copy = tmp_path / "copy"
    copy.mkdir()
    recovery = other.ask("setup.create", computer_name="Other")["kit"]["key"]
    other.ask("copy.set", place={"type": "folder", "path": str(copy)})
    other.until(lambda: other.ask("state")["copy"]["last"], "the first copy")
    go_on = page.get_by_role("button", name="Next", exact=True)
    page.goto(desk.address)
    page.get_by_role("button", name="Use my recovery kit").click()
    page.get_by_label("Name of this computer").fill("Desk")
    go_on.click()
    page.get_by_label("Another folder").check()
    page.get_by_label("Path of the folder").fill(str(copy))
    go_on.click()
    expect(title(page)).to_have_text("Type in your recovery key")
    page.get_by_label("Recovery key", exact=True).fill(recovery)
    desk.stop()
    server = curious(*place(desk))
    go_on.click()
    expect(title(page)).to_have_text(OVER)
    assert [heard.split("\n")[0] for heard in server.heard] == ["/hello"]
    assert recovery not in "".join(server.heard)


# These have no channel, and `history` finds nothing in what they keep.
OF_PLAYWRIGHT = ("chromium", "firefox", "webkit")


def history(profile):
    """The addresses that a browser has kept, if it is an Edge or a Chrome."""
    file = profile / "Default" / "History"
    if not file.is_file():
        return []
    database = sqlite3.connect(f"{file.as_uri()}?mode=ro", uri=True)
    try:
        return [url for (url,) in database.execute("select url from urls")]
    finally:
        database.close()


def test_what_the_browser_keeps_is_worth_nothing(start, browser, tmp_path):
    """Browsers write addresses into their history, also with the part after `#`, and often send it to other computers."""
    desk = start()
    profile = tmp_path / "profile"
    channel = None if BROWSER in OF_PLAYWRIGHT else BROWSER
    options = {"channel": channel, "headless": True, "locale": "en-GB"}
    context = browser.browser_type.launch_persistent_context(profile, **options)
    page = context.pages[0]
    address = desk.address
    page.goto(address)
    expect(title(page)).to_have_text(HELLO)
    key = page.evaluate("sessionStorage.getItem('mytopus-page')")
    page.wait_for_timeout(2000)
    context.close()
    kept = history(profile)
    assert kept or BROWSER in OF_PLAYWRIGHT
    assert not any(key in url for url in kept)

    # The program still runs, and somebody has the whole address from there.
    context = browser.browser_type.launch_persistent_context(tmp_path / "another", **options)
    page = context.pages[0]
    page.goto(address)
    expect(title(page)).to_have_text(NOT_CONNECTED)
    context.close()
    assert desk.ask("state")["phase"] == "new"
