"""What is in the installer for Windows, what it does, and what the uninstaller does.

Build it first with `cargo tauri build`. What is installed here gets into a temporary folder, with a made-up registry.
"""

import contextlib
import ctypes
import json
import os
import re
import shutil
import subprocess
import sys
import time
import winreg
from pathlib import Path

import pytest

import native
from conftest import AGENTS, TARGET
from unpack import parts_of, texts_in

DESKTOP = Path(__file__).resolve().parents[1]
# With `cargo tauri build --debug` and MYTOPUS_TEST_BUILD=debug, the installer itself can be tried much faster.
RELEASE = TARGET / os.environ.get("MYTOPUS_TEST_BUILD", "release")
PARTS = RELEASE / "nsis" / "x64"
VERSION = "0.1.1"
INSTALLER = RELEASE / "bundle" / "nsis" / f"Mytopus_{VERSION}_x64-setup.exe"
PROGRAM = DESKTOP / "binaries" / "mytopus-x86_64-pc-windows-msvc.exe"

FILES = {"mytopus-desktop.exe", "mytopus.exe", "LICENSE.txt", "LIBRARIES.txt", "uninstall.exe"}
WINDOWS = r"Software\Microsoft\Windows\CurrentVersion"

pytestmark = pytest.mark.skipif(not INSTALLER.is_file(), reason="The installer is not built.")

ALL = {"text": True, "skills": True, "tools": True, "extras": True, "start_note": True}


# ---- what is inside ----


@pytest.fixture(scope="module")
def parts():
    return parts_of(INSTALLER)


def test_it_brings_everything_along(parts):
    for file in (PROGRAM, DESKTOP.parent / "LICENSE", DESKTOP / "binaries" / "libraries.txt"):
        assert file.read_bytes() in parts, f"{file.name} is missing"
    app = without_mark((RELEASE / "mytopus-desktop.exe").read_bytes())
    assert app in [without_mark(p) for p in parts if len(p) == len(app)], "The app is missing"


def without_mark(app):
    """Tauri can write into the app what kind of installer it came with. Everything else stays the same."""
    return app.replace(b"__TAURI_BUNDLE_TYPE_VAR_NSS", b"__TAURI_BUNDLE_TYPE_VAR_UNK")


def test_it_is_for_one_person_and_needs_no_administrator():
    data = INSTALLER.read_bytes()
    assert b'level="asInvoker"' in data
    assert b"requireAdministrator" not in data and b"highestAvailable" not in data


def test_it_says_everything_in_plain_words(parts):
    texts = texts_in(parts[0])
    assert "Mytopus gives all your AI agents one private memory" in texts
    # The words that Tauri uses by default.
    for word in ("Unable to uninstall", "Add/Reinstall components", "Failed to kill", "Delete the application data"):
        assert word not in texts, word


def test_nobody_can_see_who_built_it(parts):
    """Not in the installer, not in the programs, and in nothing else that comes out of it."""
    files = {file.name: file.read_bytes() for file in (INSTALLER, RELEASE / "mytopus-desktop.exe", PROGRAM)}
    files |= {f"part {number} of the installer": part for number, part in enumerate(parts)}
    words = about_this_computer()
    found = []
    for name, data in files.items():
        data = plain(data)
        found += [f"{name}: {word}" for word in words if word in data]
    assert found == []


def about_this_computer():
    """The folders and names that would tell who built it."""
    home = Path.home()
    folders = (home, DESKTOP.parent, TARGET, os.environ.get("CARGO_HOME", home / ".cargo"), "/.cargo/registry/")
    names = {home.name, native.short_name(home), os.environ["USERNAME"], os.environ["COMPUTERNAME"]}
    # A name can also be a usual word, like Max. Then only a folder with this name says something.
    texts = [*map(str, folders), *(f"/{name}/" if name.isalpha() else name for name in names)]
    return {plain(text.encode(way, "replace")) for text in texts for way in ("utf-8", "mbcs")}


def plain(data):
    """The same path can be there with one or two bytes for each letter, with / or \\, and with small or capital letters."""
    return re.sub(rb"[/\\]+", b"/", data.replace(b"\0", b"")).lower()


def test_the_way_for_tests_is_not_in_the_finished_app():
    for word in (b"MYTOPUS_TEST_DOOR", b"the page says "):
        assert word in (TARGET / "debug" / "mytopus-desktop.exe").read_bytes()
        assert word not in (RELEASE / "mytopus-desktop.exe").read_bytes()


def test_the_programs_need_nothing_from_microsoft():
    for program in (RELEASE / "mytopus-desktop.exe", PROGRAM):
        data = program.read_bytes().lower()
        for library in (b"vcruntime140.dll", b"msvcp140.dll", b"api-ms-win-crt"):
            assert library not in data, f"{program.name} needs {library}"


# ---- what the uninstaller does ----


@pytest.fixture(scope="module")
def make(tmp_path_factory):
    """Builds a small program that does what our part of the installer does."""
    tools = TARGET / ".tauri"
    compiler = next(tools.glob("NSIS-3*/makensis.exe"))
    plugins = next(tools.glob("NSIS-plugins/*/Plugins/x86-unicode"))
    folder = tmp_path_factory.mktemp("hooks")

    def one(version=VERSION, key="Software\\there is nothing"):
        out = folder / f"try{len(list(folder.iterdir()))}.exe"
        values = {
            "OUT": out, "PLUGINS": plugins, "PARTS": PARTS, "HOOKS": DESKTOP / "windows", "VERSION": version, "KEY": key,
        }
        order = [compiler, "-INPUTCHARSET", "UTF8", "-V2", *(f"-D{k}={v}" for k, v in values.items())]
        subprocess.run([*order, DESKTOP / "tests" / "hooks.nsi"], check=True, stdout=sys.stderr)
        return out

    return one


@pytest.fixture
def installed(home, start, tmp_path):
    """The app in a folder of its own, used by a person with one made-up agent."""
    folder = tmp_path / "Programme für alle"
    folder.mkdir()
    shutil.copy2(TARGET / "debug" / "mytopus-desktop.exe", folder)
    shutil.copy2(PROGRAM, folder / "mytopus.exe")
    return use(home, start, folder), folder


def use(home, start, folder):
    """A person sets up the app for developers that is in this folder, and connects a made-up agent."""
    (home.user / ".claude").mkdir()
    (home.user / ".claude" / "settings.json").write_text('{"theme": "dark"}', encoding="utf-8")
    app = start(program=folder / "mytopus-desktop.exe")
    page = app.look_inside()
    page.set_up()
    page.call("items.save", kind="instruction", area="personal", title="Tea", text="Always offer tea.", tags=[])
    stamp = page.call("agents.preview", id="claude-code", options=ALL)["stamp"]
    assert "error" not in page.call("agents.connect", id="claude-code", options=ALL, stamp=stamp)
    assert (home.own / "bin" / "mytopus.exe").is_file()
    assert traces(home), "The agent is not connected."
    return app


def traces(home):
    """The files of the agent in which Mytopus is."""
    files = [f for f in home.user.rglob("*") if f.is_file() and home.own not in f.parents]
    files = [f for f in files if home.user / "Mytopus" not in f.parents]
    return [f for f in files if b"mytopus" in f.read_bytes().lower()]


def with_app(home, folder):
    return {**home.variables(), "MYTOPUS_TEST_APP": str(folder)}


def run(program, home, folder, *args, **variables):
    """Without /S, a message would wait for a person."""
    return subprocess.run([program, "/S", *args], env={**with_app(home, folder), **variables}, timeout=180).returncode


def test_removing_the_app_leaves_the_memory_and_nothing_else(installed, make, home):
    app, folder = installed
    before = {f for f in (home.user / "Mytopus").rglob("*") if f.is_file()}
    assert before
    assert run(make(), home, folder) == 0
    assert app.ends(5) == 0, "The app was not closed."
    assert traces(home) == []
    settings = json.loads((home.user / ".claude" / "settings.json").read_text(encoding="utf-8"))
    assert settings == {"theme": "dark"}
    assert not (home.own / "bin").exists()
    assert not (home.own / "webview").exists()
    assert before <= {f for f in (home.user / "Mytopus").rglob("*") if f.is_file()}
    assert any(home.own.iterdir()), "The keys and the history are gone."
    assert (home.own / "desktop.json").is_file()


def test_an_agent_can_remove_the_app_for_a_person(installed, make, home):
    app, folder = installed
    app.close_window()
    app.ends()
    assert len(AGENTS) >= 6
    signs = {name: "1" for name in AGENTS}
    refused = subprocess.run([folder / "mytopus.exe", "disconnect", "--all"], env={**home.variables(), **signs}, timeout=60)
    assert refused.returncode == 1 and traces(home)
    assert run(make(), home, folder, **signs) == 0
    assert traces(home) == []


def test_the_checkbox_only_forgets_the_window(installed, make, home):
    app, folder = installed
    app.close_window()
    app.ends()
    kept = {f.name for f in home.own.iterdir()} - {"bin", "webview", "desktop.json"}
    assert run(make(), home, folder, "/FORGET") == 0
    assert {f.name for f in home.own.iterdir()} == kept
    assert (home.user / "Mytopus").is_dir()


# An agent talks to the program as long as it is open. Both are in the same console.
AGENT = """
import subprocess, sys, time
order = [sys.argv[1], "mcp", "--agent", "claude-code"]
program = subprocess.Popen(order, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
print("it runs", flush=True)
program.wait()
print("it ended", flush=True)
time.sleep(60)
"""


def test_only_the_program_that_an_agent_uses_is_stopped(installed, make, home):
    app, folder = installed
    app.close_window()
    app.ends()
    agent = subprocess.Popen(
        [sys.executable, "-c", AGENT, home.own / "bin" / "mytopus.exe"],
        env=home.variables(), stdout=subprocess.PIPE, text=True, creationflags=subprocess.CREATE_NO_WINDOW,
    )
    try:
        assert agent.stdout.readline() == "it runs\n"
        assert run(make(), home, folder) == 0
        assert not (home.own / "bin").exists()
        assert agent.stdout.readline() == "it ended\n"
        time.sleep(1)
        assert agent.poll() is None, "The agent was stopped too."
    finally:
        agent.kill()
        agent.wait()


def test_a_new_version_keeps_the_agents_connected(installed, make, home):
    def everything():
        # WebView2 may still be cleaning up its own folder.
        files = [f for f in home.user.rglob("*") if home.own / "webview" not in f.parents and f.is_file()]
        return {f: f.read_bytes() for f in files}

    app, folder = installed
    app.close_window()
    app.ends()
    before = everything()
    assert traces(home) and home.own / "bin" / "mytopus.exe" in before
    # Every Windows has a version there, and it is never ours.
    other = make(key="SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion")
    assert run(other, home, folder, "/INSTALL") == 0
    assert everything() == before


def test_the_same_version_can_be_removed_with_its_installer(installed, make, home):
    _, folder = installed
    same = make(version=windows_version(), key="SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion")
    assert run(same, home, folder, "/INSTALL") == 0
    assert traces(home) == []


def windows_version():
    with winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft\Windows NT\CurrentVersion") as key:
        return winreg.QueryValueEx(key, "DisplayVersion")[0]


def test_somebody_who_never_used_the_app_can_remove_it(make, home, tmp_path):
    shutil.copy2(PROGRAM, tmp_path / "mytopus.exe")
    program = make()
    for _ in range(2):
        assert run(program, home, tmp_path) == 0
        assert list(home.user.iterdir()) == []
        # The second time, not even the program is there.
        (tmp_path / "mytopus.exe").unlink(missing_ok=True)


def test_a_person_reads_that_the_memory_stays(make, home, tmp_path):
    (home.user / "Mytopus").mkdir()
    process = subprocess.Popen([make()], env=with_app(home, tmp_path))
    try:
        # The window of the uninstaller itself is a dialog too.
        message = native.wait_until(
            lambda: next((d for d in native.windows_of(process.pid, native.DIALOG) if "still on this" in native.words_in(d)), None),
            "the message")
        text = native.words_in(message)
        assert str(home.user / "Mytopus") in text and str(home.own) in text
        native.click(message, "OK")
        assert process.wait(20) == 0
    finally:
        if process.poll() is None:
            process.kill()
    assert os.listdir(home.user / "Mytopus") == []


# ---- installing and removing it ----


# At the beginning of the installer and of the uninstaller. What they take for the registry of this person is a file.
OWN_REGISTRY = """
  System::Call 'advapi32::RegLoadAppKeyW(w "FILE", *p .r0, i 0xF003F, i 0, i 0) i .r1'
  ${If} $1 = 0
    System::Call 'advapi32::RegOverridePredefKey(p 0x80000001, p r0) i .r1'
  ${EndIf}
  ${If} $1 <> 0
    SetErrorLevel 99
    Quit
  ${EndIf}
"""


@pytest.fixture
def twin(tmp_path):
    """The same installer, but it can't change anything outside of this folder."""
    folder, registry = tmp_path / "twin", tmp_path / "registry"
    shutil.copytree(PARTS, folder, ignore=shutil.ignore_patterns("*.exe"))
    script = (PARTS / "installer.nsi").read_text(encoding="utf-8")
    for old, new in {
        # Packing takes a minute.
        'SetCompressor /SOLID "lzma"\n': "SetCompress off\n",
        "Function .onInit\n": "Function .onInit\n" + OWN_REGISTRY.replace("FILE", str(registry)),
        "Function un.onInit\n": "Function un.onInit\n" + OWN_REGISTRY.replace("FILE", str(registry)),
        # Windows itself keeps the list of files that somebody opened with an app.
        "!insertmacro DeleteAppUserModelId\n": "\n",
    }.items():
        assert script.count(old) == 1, old
        script = script.replace(old, new)
    (folder / "installer.nsi").write_text(script, encoding="utf-8", newline="\n")
    compiler = next((TARGET / ".tauri").glob("NSIS-3*/makensis.exe"))
    subprocess.run([compiler, "-INPUTCHARSET", "UTF8", "-V2", folder / "installer.nsi"], check=True, stdout=sys.stderr)
    # Every person has these. In a registry without them, an installer can't write.
    with opened(registry) as top:
        for path in ("Uninstall", "Run", r"Explorer\StartupApproved\Run"):
            steps = rf"{WINDOWS}\{path}".split("\\")
            for number in range(len(steps)):
                winreg.CloseKey(winreg.CreateKey(top, "\\".join(steps[: number + 1])))
    return folder / "nsis-output.exe", registry


@contextlib.contextmanager
def opened(registry):
    """The top folder of a made-up registry."""
    top = ctypes.c_void_p()
    problem = ctypes.windll.advapi32.RegLoadAppKeyW(str(registry), ctypes.byref(top), winreg.KEY_ALL_ACCESS, 0, 0)
    if problem:
        raise OSError(problem, "The made-up registry can't be opened.")
    try:
        yield top.value
    finally:
        winreg.CloseKey(top.value)


def ours_in(registry):
    """What is about Mytopus in a made-up registry: the values with their folders."""
    found = {}
    with opened(registry) as top:
        folders = [""]
        while folders:
            path = folders.pop()
            with winreg.OpenKey(top, path) as key:
                below, count, _ = winreg.QueryInfoKey(key)
                folders += [f"{path}\\{winreg.EnumKey(key, number)}".lstrip("\\") for number in range(below)]
                values = dict(winreg.EnumValue(key, number)[:2] for number in range(count))
            if "mytopus" in f"{path} {values}".lower():
                found[path] = values
    return found


def ours_on_this_computer():
    """What is about Mytopus in the real places that an installer writes to. It only looks there."""
    found = []
    for path in (r"Software\Mytopus", rf"{WINDOWS}\Uninstall\Mytopus"):
        with contextlib.suppress(FileNotFoundError):
            winreg.CloseKey(winreg.OpenKey(winreg.HKEY_CURRENT_USER, path))
            found.append(path)
    with contextlib.suppress(FileNotFoundError), winreg.OpenKey(winreg.HKEY_CURRENT_USER, rf"{WINDOWS}\Run") as key:
        found.append(winreg.QueryValueEx(key, "Mytopus"))
    with winreg.OpenKey(winreg.HKEY_CURRENT_USER, rf"{WINDOWS}\Explorer\Shell Folders") as key:
        icons = [Path(winreg.QueryValueEx(key, place)[0], "Mytopus.lnk") for place in ("Programs", "Desktop")]
    return found + [icon for icon in icons if icon.exists()]


def test_a_whole_life(twin, home, start, tmp_path):
    """Really installs it, uses it, installs it once more, and removes it."""
    installer, registry = twin
    before = ours_on_this_computer()
    folder = tmp_path / "Programme für alle" / "Mytopus"
    temporary = tmp_path / "temporary"
    temporary.mkdir()
    variables = {**home.variables(), "TEMP": str(temporary), "TMP": str(temporary)}
    # NSIS takes everything after /D= as the folder, so there may be no quotes. /NS means: no icons on the desktop.
    install = f'"{installer}" /S /NS /D={folder}'
    assert subprocess.run(install, env=variables, timeout=120).returncode == 0
    assert {file.name for file in folder.iterdir()} == FILES
    listed = ours_in(registry)[rf"{WINDOWS}\Uninstall\Mytopus"]
    assert (listed["DisplayName"], listed["DisplayVersion"]) == ("Mytopus", VERSION)
    assert listed["UninstallString"] == f'"{folder / "uninstall.exe"}"'

    # The finished app lets no test in, so the one for developers does the first steps.
    first = use(home, start, TARGET / "debug")
    first.close_window()
    assert first.ends() == 0
    connected = {f: f.read_bytes() for f in traces(home)}

    # Installing it again closes the app, and the agents stay connected.
    app = start(program=folder / "mytopus-desktop.exe")
    app.shows_window()
    assert subprocess.run(install, env=variables, timeout=120).returncode == 0
    assert app.ends(5) == 0
    assert {f: f.read_bytes() for f in traces(home)} == connected

    # What the app writes when it starts with the computer, and what the task manager adds.
    with opened(registry) as top:
        for path in ("Run", r"Explorer\StartupApproved\Run"):
            with winreg.OpenKey(top, rf"{WINDOWS}\{path}", access=winreg.KEY_SET_VALUE) as key:
                winreg.SetValueEx(key, "Mytopus", 0, winreg.REG_SZ, f'"{folder / "mytopus-desktop.exe"}"')
    app = start(program=folder / "mytopus-desktop.exe")
    app.shows_window()
    subprocess.run([folder / "uninstall.exe", "/S"], env=variables, check=True, timeout=60)

    def is_removed():
        # The uninstaller goes on in a copy of itself, and has the registry open.
        with contextlib.suppress(OSError):
            return not folder.exists() and not ours_in(registry)

    native.wait_until(is_removed, "everything is removed", 120)
    assert app.ends(5) == 0
    assert traces(home) == []
    assert json.loads((home.user / ".claude" / "settings.json").read_text(encoding="utf-8")) == {"theme": "dark"}
    assert not (home.own / "bin").exists() and not (home.own / "webview").exists()
    assert any((home.user / "Mytopus").rglob("*")), "The memory is gone."
    assert ours_on_this_computer() == before
