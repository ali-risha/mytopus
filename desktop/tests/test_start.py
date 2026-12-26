"""The app starts, stays, and is there only once. These are the only tests of the whole app for Mac and Linux.

`MYTOPUS_DESKTOP` can name the program to try, for example an AppImage, or the one inside Mytopus.app. On Linux without a
screen, run them with `dbus-run-session xvfb-run python -m pytest tests/test_start.py`.
"""

import subprocess
import time

import pytest

from conftest import APP, IS_WINDOWS

pytestmark = pytest.mark.skipif(not APP.is_file(), reason=f"The app is not built: {APP}")


def test_it_starts_and_stays_and_is_there_only_once(home):
    app = subprocess.Popen([APP], env=home.variables(), cwd=home.folder)
    try:
        # If something is wrong with the window, the app has ended by then.
        time.sleep(15)
        assert app.poll() is None, f"It ended with {app.returncode}."
        assert (home.own / "webview").is_dir() or list(home.own.iterdir()), "It did nothing."
        # The second one only shows the window of the first one.
        assert subprocess.run([APP], env=home.variables(), cwd=home.folder, timeout=30).returncode == 0
        assert app.poll() is None
        if IS_WINDOWS:
            # On other systems, the libraries for windows keep something there themselves.
            assert list(home.elsewhere.iterdir()) == [], "Something was written outside of the home."
    finally:
        app.terminate()
        app.wait(30)
