"""Really installs Mytopus on Windows, and removes it again.

Only on the computers of GitHub, because nobody uses them.
"""

import os
import subprocess
import winreg
from pathlib import Path

import pytest

import native
from test_installer import FILES, INSTALLER

pytestmark = pytest.mark.skipif(
    os.environ.get("RUNNER_ENVIRONMENT") != "github-hosted" or not INSTALLER.is_file(),
    reason="Only on the computers of GitHub.",
)

LIST = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Mytopus"
RUN = r"Software\Microsoft\Windows\CurrentVersion\Run"


def value(path, name):
    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, path) as key:
            return winreg.QueryValueEx(key, name)[0]
    except FileNotFoundError:
        return None


def test_install_use_update_and_remove(home, start):
    folder = Path(os.environ["LOCALAPPDATA"], "Mytopus")
    menu = Path(os.environ["APPDATA"], "Microsoft", "Windows", "Start Menu", "Programs", "Mytopus.lnk")
    assert not folder.exists(), "Mytopus is already installed here."
    subprocess.run([INSTALLER, "/S"], check=True, timeout=300)
    assert {f.name for f in folder.iterdir()} == FILES
    assert menu.is_file()
    assert value(LIST, "DisplayName") == "Mytopus"

    app = start(program=folder / "mytopus-desktop.exe")
    native.wait_until(lambda: any(native.is_visible(w) for w in native.windows_of(app.process.pid)), "the window", 60)
    # A new version closes the app first.
    subprocess.run([INSTALLER, "/S"], check=True, timeout=300)
    assert app.ends(5) == 0

    with winreg.CreateKey(winreg.HKEY_CURRENT_USER, RUN) as key:
        winreg.SetValueEx(key, "Mytopus", 0, winreg.REG_SZ, "made up")
    # With a made-up personal folder, Windows would name a made-up start menu to the uninstaller as well.
    real = {name: os.environ[name] for name in ("USERPROFILE", "APPDATA", "LOCALAPPDATA")}
    subprocess.run([folder / "uninstall.exe", "/S"], env={**home.variables(), **real}, check=True, timeout=60)
    # The uninstaller goes on in a copy of itself.
    native.wait_until(lambda: not folder.exists(), "the folder is gone", 120)
    native.wait_until(lambda: value(LIST, "DisplayName") is None, "it is not in the list of programs any more", 30)
    assert value(RUN, "Mytopus") is None
    assert not menu.exists()
