"""Starts the real app, in a made-up home in a temporary folder, and looks at its window.

Build it first with `cargo build`. Only a build for developers lets a test look into its page. Most of these tests need
Windows. `test_start.py` is for all systems.
"""

import json
import os
import queue
import re
import shutil
import subprocess
import sys
import threading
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
# What agents set for the commands that they run, as the program knows them.
AGENTS = re.findall(
    r'"(\w+)"', re.search(r"const AGENTS.*?;.*?;", (HERE.parents[1] / "crates/cli/src/ui.rs").read_text("utf-8"), re.S)[0]
)
# What does not belong to the made-up computer. An agent can be the one who runs these tests.
OWN = ("MYTOPUS", "WEBVIEW2", *AGENTS)
WINDOW = "Mytopus"
# So begins an answer, see src/test_door.rs.
ANSWER = "the page says "
PRESS = """async (name) => {
  const { default: words } = await import('/strings/en.js');
  const things = [...document.querySelectorAll('button, a, label, summary')].filter((thing) => thing.checkVisibility());
  const found = things.find((thing) => thing.innerText.trim().startsWith(words[name]));
  if (!found || found.disabled) return false;
  found.click();
  return true;
}"""
WRITE = """([field, text]) => {
  const found = document.querySelector(field);
  found.value = text;
  found.dispatchEvent(new Event('input', { bubbles: true }));
}"""

sys.dont_write_bytecode = True


class Home:
    """A computer with nothing on it but this folder."""

    def __init__(self, folder):
        self.folder = folder
        self.user = folder / "Zoë 触手"
        self.own = self.user / ".mytopus"
        self.elsewhere = folder / "elsewhere"
        # The dialogs of Windows complain if there is no desktop.
        for new in (self.user, self.elsewhere / "Desktop", self.elsewhere / "Documents"):
            new.mkdir(parents=True)

    @property
    def strays(self):
        """The files that were written outside of the home of Mytopus."""
        return [found for found in self.elsewhere.rglob("*") if found.is_file()]

    def variables(self):
        # Everything that could lead to the files of the person who runs the tests points into the folder.
        return {
            **{name: value for name, value in os.environ.items() if not name.upper().startswith(OWN)},
            "MYTOPUS_USER_HOME": str(self.user),
            "MYTOPUS_HOME": str(self.own),
            "MYTOPUS_BRAIN": str(self.user / "Mytopus"),
            "MYTOPUS_KEYSTORE": "file",
            **{name: str(self.elsewhere) for name in OTHER_HOMES},
        }


class Running:
    """The app while it runs."""

    def __init__(self, home, *args, program=APP):
        self.home = home
        self.process = subprocess.Popen(
            [program, *args], env={**home.variables(), "MYTOPUS_TEST_DOOR": "open"}, cwd=home.folder,
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, encoding="utf-8",
        )
        self.answers = queue.Queue()
        threading.Thread(target=self._listen, daemon=True).start()

    def _listen(self):
        for line in self.process.stdout:
            if line.startswith(ANSWER):
                self.answers.put(json.loads(line.removeprefix(ANSWER)))

    def evaluate(self, source):
        """What JavaScript says in the page. None if there is no page, or if it does not answer."""
        self.process.stdin.write(json.dumps(source) + "\n")
        self.process.stdin.flush()
        return self.answers.get(timeout=30)

    def look_inside(self):
        self.shows_window()
        return Page(self)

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

    def __init__(self, app):
        self.app = app
        self.asked = 0
        is_there = "document.readyState === 'complete' && document.querySelector('h1') !== null"
        native.wait_until(lambda: app.evaluate(is_there), "the page is there", 60)

    def run(self, source, argument=None):
        """The value of an expression. A function, which begins with ( or async, gets called with the argument."""
        if source.startswith(("(", "async")):
            source = f"({source})({json.dumps(argument)})"
        self.asked += 1
        answer = f"window.answer{self.asked}"
        self.app.evaluate(
            f"""{answer} = null;
            (async () => ({source}))().then(
              (value) => {{ {answer} = {{ value: value ?? null }}; }},
              (error) => {{ {answer} = {{ problem: String(error) }}; }},
            );
            0"""
        )
        said = native.wait_until(lambda: self.app.evaluate(answer), f"an answer to {source}")
        assert "problem" not in said, said["problem"]
        return said["value"]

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

    def press(self, name):
        """Clicks on what has this name in ui/app/strings/en.js, as soon as it is there."""
        native.wait_until(lambda: self.run(PRESS, name), f"{name} can be pressed")

    def write(self, field, text):
        """Writes into a field, as if a person typed it."""
        self.run(WRITE, [field, text])

    def says(self, name):
        """Waits for the text that has this name in ui/app/strings/en.js."""
        self.shows(self.run("async (name) => (await import('/strings/en.js')).default[name]", name))

    def shows(self, text):
        """Waits until a person can read it."""
        native.wait_until(lambda: self.run("(text) => document.body.innerText.includes(text)", text), f"it says {text}")

    @property
    def problems(self):
        """What a developer would see in the console."""
        return self.run("window.problems")


@pytest.fixture
def home(tmp_path):
    made_up = Home(tmp_path / "home")
    yield made_up
    # The dialogs of Windows leave something there about the account of the person who runs the tests.
    shutil.rmtree(made_up.elsewhere, ignore_errors=True)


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
