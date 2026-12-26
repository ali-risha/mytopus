"""The real program keeps to the same contract as the pretend one.

Build it first with `cargo build -p mytopus --example try_the_screens`. `MYTOPUS_SCREENS` can name another place of the
built program. Everything happens in temporary folders, never in the files of the person.
"""

import json
import os
import subprocess
import time
import urllib.error
import urllib.request
from pathlib import Path

import pytest

from mock.contract import ERROR_CODES, METHODS, check_answer, check_request

ROOT = Path(__file__).resolve().parents[2]
NAME = "try_the_screens.exe" if os.name == "nt" else "try_the_screens"
TARGET = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target"))
PROGRAM = Path(os.environ.get("MYTOPUS_SCREENS", TARGET / "debug" / "examples" / NAME))

pytestmark = pytest.mark.skipif(not PROGRAM.is_file(), reason="The real program is not built.")
used = set()


class Refused(Exception):
    def __init__(self, problem):
        super().__init__(problem["message"])
        self.code = problem["code"]


class Computer:
    """One running program with a home of its own."""

    def __init__(self, folder):
        self.folder = folder
        self.process = subprocess.Popen([PROGRAM, folder], stdout=subprocess.PIPE, text=True)
        self.page, password = self.process.stdout.readline().strip().split("#token=")
        self.headers = {"Content-Type": "application/json", "X-Mytopus-Token": password}

    def ask(self, method, **params):
        assert check_request(method, params) == []
        used.add(method)
        body = json.dumps(params).encode()
        request = urllib.request.Request(f"{self.page}api/{method}", body, self.headers)
        try:
            with urllib.request.urlopen(request, timeout=60) as reply:
                answer = json.load(reply)
        except urllib.error.HTTPError as error:
            problem = json.load(error)
            assert set(problem) == {"code", "message", "hint"}
            assert problem["code"] in ERROR_CODES
            raise Refused(problem) from None
        assert check_answer(method, answer) == []
        return answer

    def refused(self, method, **params):
        with pytest.raises(Refused) as caught:
            self.ask(method, **params)
        return caught.value.code

    def until(self, works, what):
        end = time.monotonic() + 40
        while time.monotonic() < end:
            if works():
                return
            time.sleep(0.2)
        pytest.fail(f"It never happened: {what}")

    def write(self, name, text):
        file = self.folder / "user" / name
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_text(text, encoding="utf-8")


@pytest.fixture
def start(tmp_path):
    started = []

    def one(name):
        started.append(Computer(tmp_path / name))
        return started[-1]

    yield one
    for computer in started:
        computer.process.kill()
        computer.process.wait()


def test_everyday_things(start):
    desk = start("desk")
    assert desk.ask("state")["phase"] == "new"
    assert desk.refused("items.list") == "not_ready"
    assert desk.ask("setup.look")["keychain"] == "file"
    kit = desk.ask("setup.create", computer_name="Desk")["kit"]
    assert desk.refused("recovery.confirm", typed="nothing") == "wrong"
    desk.ask("recovery.confirm", typed=kit["key"][-6:])
    assert desk.ask("recovery.test", key=kit["key"]) == {"works": True}
    assert desk.ask("recovery.new")["kit"]["key"] != kit["key"]
    state = desk.ask("state")
    assert (state["phase"], state["kit_saved"]) == ("ready", True)

    area = desk.ask("areas.save", title="Garden", project=True, chats="full", folders=[str(desk.folder)])["id"]
    assert len(desk.ask("areas.list")["areas"]) == 2
    one = desk.ask("items.save", kind="fact", area=area, title="Roses", text="Water them.", tags=["plants"])["id"]
    files = [{"path": "steps.md", "text": "One, two."}]
    skill = desk.ask("items.save", kind="skill", area="personal", title="cake", text="Bake it.", files=files)["id"]
    assert desk.ask("items.get", id=skill)["files"][0]["text"] == "One, two."
    whole = desk.ask("items.get", id=one)
    change = {"id": one, "kind": "fact", "area": area, "title": "Roses", "text": "Water them often."}
    desk.ask("items.save", heads=whole["heads"], **change)
    assert desk.refused("items.save", heads=whole["heads"], **change) == "changed"
    version = desk.ask("items.get", id=one)["versions"][0]["version"]
    assert desk.ask("items.version", id=one, version=version)["text"] == "Water them often."
    desk.ask("items.move", ids=[one], area="personal")
    desk.ask("items.delete", ids=[one])
    assert desk.ask("items.list", deleted=True)["total"] == 1
    desk.ask("items.restore", ids=[one])
    assert desk.ask("items.list", query="water", kind="fact", area="personal", limit=5, offset=0)["total"] == 1

    group = desk.ask("activity.list", limit=20)["groups"][0]
    last = next(c for c in group["changes"] if c["can_undo"])
    desk.ask("activity.undo", id=last["id"], version=last["version"])
    assert desk.ask("items.list", deleted=True)["items"][0]["id"] == one
    desk.ask("items.restore", ids=[one])
    assert desk.ask("activity.undo_chat", agent="nobody", session="none")["undone"] == 0
    assert desk.ask("waiting.list") == {"items": [], "choices": []}
    for method in ("waiting.approve", "waiting.reject", "waiting.choose"):
        assert desk.refused(method, id=one, version=version) == "changed"

    task = desk.ask("tasks.save", area="personal", title="Buy flour", text="Two bags.")["id"]
    desk.ask("tasks.set", id=task, state="done")
    assert desk.ask("tasks.list", area="personal")["tasks"][0]["state"] == "done"

    other = desk.ask("agents.other", name="Kitchen helper")
    assert "mcpServers" in other["text"]
    assert desk.ask("agents.list")["agents"][-1]["name"] == "Kitchen helper"
    desk.ask("agents.forget", id=other["id"])
    login = {"type": "http", "url": "https://example.com/mcp", "headers": {"Authorization": {"secret": "shop/AUTH"}}}
    desk.ask("items.save", kind="tool", area="personal", title="shop", text=json.dumps(login))
    desk.ask("secrets.set", name="shop/AUTH", value="made up")
    assert desk.ask("secrets.list")["secrets"] == [{"name": "shop/AUTH", "tools": ["shop"], "saved": True}]
    desk.ask("secrets.delete", name="shop/AUTH")

    assert desk.ask("chats.list", query="cake", area="personal", limit=5)["total"] == 0
    assert desk.ask("chats.bring_in") == {"added": 0}
    for method in ("chats.get", "chats.continue", "chats.erase"):
        assert desk.refused(method, id=one) == "not_found"

    settings = desk.ask("settings.get")
    assert Path(settings["brain_folder"]) == desk.folder / "user" / "Mytopus"
    desk.ask("settings.set", theme="dark", language="en", approve_on_each_computer=True)
    assert desk.ask("settings.get")["theme"] == "dark"
    out = desk.folder / "out"
    out.mkdir()
    assert desk.ask("export", path=str(out))["files"] > 3
    assert desk.ask("items.erase", id=one) == {"still_seen": []}
    desk.ask("areas.delete", id=area, move_to="personal")
    assert desk.refused("areas.delete", id="personal") == "not_allowed"


def test_several_computers(start, tmp_path):
    storage = tmp_path / "storage"
    storage.mkdir()
    place = {"type": "folder", "path": str(storage)}
    desk = start("desk")
    kit = desk.ask("setup.create", computer_name="Desk")["kit"]
    desk.ask("recovery.confirm", typed=kit["key"][-6:])
    desk.ask("items.save", kind="fact", area="personal", title="Roses", text="Water them.")
    assert desk.refused("computers.add_start") == "no_copy"
    missing = desk.ask("copy.check", place={"type": "folder", "path": str(tmp_path / "missing")})
    assert (missing["ok"], missing["problem"] is None) == (False, False)
    assert desk.ask("copy.check", place=place)["ok"]
    desk.ask("copy.set", place=place)
    desk.ask("copy.now")
    desk.until(lambda: desk.ask("state")["copy"]["last"], "the first copy")
    assert desk.ask("copy.get")["place"] == place

    laptop = start("laptop")
    assert laptop.ask("copy.check", place=place)["has_brain"]
    code = desk.ask("computers.add_start")["code"]
    laptop.ask("setup.join_start", code=code, place=place, computer_name="Laptop")
    waits = lambda: laptop.ask("setup.join_status")["state"] == "waiting"  # noqa: E731
    desk.until(lambda: waits() and desk.ask("computers.add_status")["state"] == "asking", "the laptop asks")
    assert desk.ask("computers.add_status")["name"] == "Laptop"
    desk.ask("computers.add_answer", yes=True)
    laptop.until(lambda: laptop.ask("setup.join_status")["state"] == "ready", "the laptop is let in")
    assert laptop.ask("items.list")["items"][0]["title"] == "Roses"

    laptop.ask("items.save", kind="fact", area="personal", title="Cake", text="With cherries.")
    laptop.ask("copy.now")
    arrived = lambda: (desk.ask("copy.now"), desk.ask("items.list")["total"] == 2)[1]  # noqa: E731
    desk.until(arrived, "the desk sees what the laptop saved")

    phone = start("phone")
    wrong = {"key": "AGE-SECRET-KEY-PQ-1XXXX", "place": place, "computer_name": "Phone"}
    assert phone.refused("setup.recover", **wrong) == "wrong"
    phone.ask("setup.recover", key=kit["key"], place=place, computer_name="Phone")
    assert phone.ask("items.list")["total"] == 2
    removed = phone.ask("state")["computer"]["id"]
    desk.until(lambda: (desk.ask("copy.now"), len(desk.ask("computers.list")["computers"]) == 3)[1], "three computers")
    desk.ask("computers.remove", id=removed)
    phone.ask("copy.now")
    phone.until(lambda: phone.ask("state")["phase"] == "removed", "the phone is out")
    assert phone.refused("items.list") == "not_allowed"
    desk.ask("copy.set", place=None)
    assert not desk.ask("state")["copy"]["on"]


def test_every_method_was_used():
    """Without `open`, which shows a folder on the screen, and what needs an agent with files."""
    if len(used) < 5:
        pytest.skip("Only together with the other tests of this file.")
    agents = {"agents.preview", "agents.connect", "agents.disconnect", "agents.look", "agents.bring_in"}
    assert set(METHODS) - used == agents | {"open", "chats.move"}
