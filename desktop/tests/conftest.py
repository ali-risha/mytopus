"""Starts the real app, in a made-up home in a temporary folder, and looks at its window.

Build it first with `cargo build`. Only a build for developers lets a test look into its page. Most of these tests need
Windows. `test_start.py` is for all systems.
"""

import os
import socket
import subprocess
import sys
from contextlib import contextmanager
from pathlib import Path

import pytest

IS_WINDOWS = os.name == "nt"
if IS_WINDOWS:
    import native

collect_ignore = [] if IS_WINDOWS else ["test_app.py", "test_installer.py", "test_real_install.py"]

HERE = Path(__file__).resolve().parent
TARGET = Path(os.environ.get("CARGO_TARGET_DIR", HERE.parent / "target"))
NAME = "mytopus-desktop.exe" if IS_WINDOWS else "mytopus-desktop"
APP = Path(os.environ.get("MYTOPUS_DESKTOP", TARGET / "debug" / NAME))
# Where systems and libraries look for the files of a person.
OTHER_HOMES = (
    "HOME", "USERPROFILE", "APPDATA", "LOCALAPPDATA", "XDG_CACHE_HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME",
)
PAGE = "http://tauri.localhost/"
WINDOW = "Mytopus"

sys.dont_write_bytecode = True


class Home:
    """A computer with nothing on it but this folder."""

    def __init__(self, folder):
        self.folder = folder
        self.user = folder / "Zoë 触手"
        self.own = self.user / ".mytopus"
        self.elsewhere = folder / "elsewhere"
        for new in (self.user, self.elsewhere):
            new.mkdir(parents=True)

    def variables(self):
        # Everything that could lead to the files of the person who runs the tests points into the folder.
        return {
            **{name: value for name, value in os.environ.items() if not name.upper().startswith(("MYTOPUS", "WEBVIEW2"))},
            "MYTOPUS_USER_HOME": str(self.user),
            "MYTOPUS_HOME": str(self.own),
            "MYTOPUS_BRAIN": str(self.user / "Mytopus"),
            "MYTOPUS_KEYSTORE": "file",
            **{name: str(self.elsewhere) for name in OTHER_HOMES},
        }


class Running:
    """The app while it runs."""

    def __init__(self, home, *args, program=APP, is_finished=False):
        variables = home.variables()
        # The finished app would start itself again without this variable.
        if not is_finished:
            with socket.socket() as free:
                free.bind(("127.0.0.1", 0))
                self.port = free.getsockname()[1]
            variables["WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS"] = f"--remote-debugging-port={self.port}"
        self.home = home
        self.process = subprocess.Popen([program, *args], env=variables, cwd=home.folder)

    @property
    def window(self):
        """The window that a person sees, or None."""
        for window in native.windows_of(self.process.pid):
            if native.is_visible(window) and native.text_of(window) == WINDOW and native.class_of(window) != native.DIALOG:
                return window
        return None

    @property
    def icon(self):
        """What belongs to the icon next to the clock, or None."""
        return next(iter(native.windows_of(self.process.pid, native.TRAY)), None)

    def shows_window(self):
        return native.wait_until(lambda: self.window, "the window is there")

    def close_window(self):
        native.post(self.shows_window(), native.WM_CLOSE)

    def ends(self, seconds=30):
        return self.process.wait(seconds)

    def is_running(self):
        return self.process.poll() is None


class Page:
    """What is in the window."""

    def __init__(self, page):
        self.page = page
        self.console, self.requests = [], []
        page.on("console", lambda message: self.console.append(message.text))
        page.on("request", lambda request: self.requests.append(request.url))

    def run(self, source, argument=None):
        return self.page.evaluate(source, argument)

    def ask(self, command, **arguments):
        """Ask the app like the screens do. An error comes back as {'error': …}."""
        return self.run(
            "([command, args]) => window.__TAURI__.core.invoke(command, args).catch((error) => ({ error }))",
            [command, arguments],
        )

    def call(self, method, **params):
        return self.ask("call", method=method, params=params)

    def set_up(self):
        """The first steps of a new person, without the screens."""
        kit = self.call("setup.create", computer_name="Desk")["kit"]
        self.call("recovery.confirm", typed=kit["key"][-6:])


@pytest.fixture
def home(tmp_path):
    return Home(tmp_path / "home")


@pytest.fixture
def start(home):
    """Starts the app. Whatever happens, nothing is left running."""
    if not APP.is_file():
        pytest.skip(f"The app is not built: {APP}")
    started = []

    def one(*args, **options):
        started.append(Running(home, *args, **options))
        return started[-1]

    yield one
    for app in started:
        if app.is_running():
            app.process.kill()
            app.process.wait()


@pytest.fixture(scope="session")
def playwright():
    from playwright.sync_api import sync_playwright

    with sync_playwright() as playwright:
        yield playwright


@pytest.fixture
def look_into(playwright):
    @contextmanager
    def look(app):
        app.shows_window()
        address = f"http://127.0.0.1:{app.port}"
        browser = playwright.chromium.connect_over_cdp(address, timeout=60_000)
        try:
            pages = [page for context in browser.contexts for page in context.pages]
            page = next(page for page in pages if page.url.startswith(PAGE))
            page.set_default_timeout(20_000)
            page.locator("h1").first.wait_for()
            yield Page(page)
        finally:
            browser.close()

    return look
