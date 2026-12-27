"""The real program keeps to the same contract as the pretend one.

Build it first with `cargo build -p mytopus --example try_the_screens`. `MYTOPUS_SCREENS` can name another place of the
built program. Everything happens in temporary folders, never in the files of the person.
"""

import http.client
import json
import os
import random
import shutil
import subprocess
import threading
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import pytest

from mock.contract import ERROR_CODES, METHODS, check_answer, check_request
from mock.proof import Caller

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

    def __init__(self, folder, **variables):
        self.folder = folder
        pipes = {"stdin": subprocess.PIPE, "stdout": subprocess.PIPE, "text": True}
        self.process = subprocess.Popen([PROGRAM, folder], env={**os.environ, **variables}, **pipes)
        self.caller = Caller(self.process.stdout.readline().strip())
        self.origin = self.caller.origin

    @property
    def address(self):
        """What a browser can open. A new one each time, and it works once."""
        self.process.stdin.write("\n")
        self.process.stdin.flush()
        return self.process.stdout.readline().strip()

    def stop(self):
        self.process.kill()
        self.process.communicate()

    def ask(self, method, **params):
        assert check_request(method, params) == []
        used.add(method)
        works, answer = self.caller.call(method, params)
        if not works:
            assert set(answer) == {"code", "message", "hint"}
            assert answer["code"] in ERROR_CODES
            raise Refused(answer)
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
        computer.stop()


def is_out(computer):
    """Whether this computer knows that it was removed. It hears of that when it looks at the copy."""
    computer.ask("copy.now")
    return computer.ask("state")["phase"] == "removed"


def named(computer, name):
    """What this computer knows about the one with this name."""
    return [one for one in computer.ask("computers.list")["computers"] if one["name"] == name][0]


def notices(computer):
    return [(notice["id"], notice["can_close"]) for notice in computer.ask("state")["notices"]]


def test_everyday_things(start):
    desk = start("desk")
    assert desk.ask("state")["phase"] == "new"
    assert desk.refused("items.list") == "not_ready"
    assert desk.ask("setup.look")["keychain"] == "file"
    kit = desk.ask("setup.create", computer_name="Desk")["kit"]
    assert desk.refused("recovery.confirm", typed="nothing") == "wrong"
    desk.ask("recovery.confirm", typed=kit["key"][-6:])
    assert desk.ask("recovery.test", key=kit["key"]) == {"works": True, "copy": "off", "problem": None}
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
    assert desk.ask("waiting.list") == {"items": [], "choices": [], "doubles": []}
    now = desk.ask("items.get", id=one)
    again = desk.ask("items.save", kind="fact", area="personal", title="The same again", text=now["text"], tags=now["item"]["tags"])["id"]
    double = desk.ask("waiting.list")["doubles"][0]
    assert {item["id"] for item in double["items"]} == {one, again}
    assert desk.ask("state")["waiting"] == 1
    desk.ask("waiting.keep", ids=[one, again], keep=one)
    assert desk.refused("waiting.keep", ids=[one, again]) == "changed"
    for method in ("waiting.approve", "waiting.reject", "waiting.choose"):
        assert desk.refused(method, id=one, version=version) == "changed"

    task = desk.ask("tasks.save", area="personal", title="Buy flour", text="Two bags.")["id"]
    desk.ask("tasks.set", id=task, state="done")
    assert desk.ask("tasks.list", area="personal")["tasks"][0]["state"] == "done"

    other = desk.ask("agents.other", name="Kitchen helper", folder=None)
    assert "mcpServers" in other["text"]
    assert desk.ask("agents.text", id=other["id"]) == other
    assert desk.refused("agents.text", id="codex") == "not_found"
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


def use_code(desk, laptop, place, name="Laptop"):
    """The laptop uses a code of the desk. The answer is the number that both of them show then."""
    code = desk.ask("computers.add_start")["code"]
    laptop.ask("setup.join_start", code=code, place=place, computer_name=name)
    seen = {}

    def both_ask():
        seen["laptop"] = laptop.ask("setup.join_status")
        seen["desk"] = desk.ask("computers.add_status")
        return {one["state"] for one in seen.values()} == {"asking"}

    desk.until(both_ask, "both ask")
    assert seen["desk"]["name"] is None  # a stranger could write into it which number is right
    assert seen["laptop"]["check"] == seen["desk"]["check"]
    return seen["desk"]["check"]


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
    assert desk.ask("recovery.test", key=kit["key"]) == {"works": True, "copy": "works", "problem": None}
    assert desk.ask("copy.get")["place"] == place

    laptop = start("laptop")
    assert laptop.ask("copy.check", place=place)["has_brain"]
    use_code(desk, laptop, place)
    laptop.ask("setup.join_answer", yes=False)
    desk.until(lambda: desk.ask("computers.add_status")["state"] == "refused", "the desk hears of the no")
    assert laptop.ask("setup.join_status") == {"state": "refused", "check": None}
    assert len(desk.ask("computers.list")["computers"]) == 1
    check = use_code(desk, laptop, place)
    assert laptop.refused("setup.join_answer", yes=True, check="") == "changed"
    laptop.ask("setup.join_answer", yes=True, check=check)
    assert laptop.ask("setup.join_status") == {"state": "waiting", "check": check}
    assert desk.refused("computers.add_answer", yes=True) == "changed"
    let_in = {"state": "done", "name": "Laptop", "check": None}
    assert desk.ask("computers.add_answer", yes=True, check=check) == let_in
    laptop.until(lambda: laptop.ask("setup.join_status")["state"] == "ready", "the laptop is let in")
    assert desk.ask("computers.add_status") == let_in
    assert laptop.refused("setup.join_answer", yes=False) == "exists"
    assert laptop.ask("items.list")["items"][0]["title"] == "Roses"

    laptop.ask("items.save", kind="fact", area="personal", title="Cake", text="With cherries.")
    laptop.ask("copy.now")
    arrived = lambda: (desk.ask("copy.now"), desk.ask("items.list")["total"] == 2)[1]  # noqa: E731
    desk.until(arrived, "the desk sees what the laptop saved")

    # With the kit, the phone gets everything back, and the laptop is shut out, because the person has lost it.
    phone = start("phone")
    assert phone.refused("setup.recover", computer_name="Phone", remove=[]) == "not_ready"
    assert phone.refused("setup.recover_open", key="AGE-SECRET-KEY-PQ-1XXXX", place=place) == "wrong"
    found = phone.ask("setup.recover_open", key=kit["key"], place=place)
    old = {one["name"]: one["id"] for one in found["computers"]}
    assert (set(old), found["missing"], found["incomplete"]) == ({"Desk", "Laptop"}, [], False)
    assert phone.ask("state")["phase"] == "new"
    assert phone.refused("setup.recover", computer_name="Phone", remove=["nobody"]) == "not_found"
    assert phone.ask("setup.recover_look", remove=[old["Laptop"]]) == {"changes": 0}
    phone.ask("setup.recover", computer_name="Phone", remove=[old["Laptop"]])
    assert phone.ask("items.list")["total"] == 2
    removed = phone.ask("state")["computer"]["id"]
    desk.until(lambda: (desk.ask("copy.now"), len(desk.ask("computers.list")["computers"]) == 3)[1], "three computers")
    assert [one["name"] for one in desk.ask("computers.list")["computers"] if one["removed"]] == ["Laptop"]
    laptop.until(lambda: is_out(laptop), "the laptop is out")
    # The desk has done none of this itself, so it says who is new and who is out until the person has seen it.
    news = [f"computer:{removed}", f"removed:{old['Laptop']}"]
    assert notices(desk) == [(one, True) for one in news]
    for one in news:
        desk.ask("notices.close", id=one)
    assert notices(desk) == []
    desk.ask("computers.remove", id=removed)
    phone.until(lambda: is_out(phone), "the phone is out")
    assert phone.refused("items.list") == "not_allowed"
    assert phone.ask("agents.disconnect_all") == {"problems": []}
    desk.ask("copy.set", place=None)
    assert not desk.ask("state")["copy"]["on"]


def test_computers_that_remove_each_other(start, tmp_path):
    """The desk and the laptop remove each other while neither hears of the other one. The mini decides."""
    storage, elsewhere = tmp_path / "storage", tmp_path / "elsewhere"
    storage.mkdir()

    def exchange():
        """Like a cloud drive that brings the folders of two computers together."""
        for one, other in ((storage, elsewhere), (elsewhere, storage)):
            for file in one.rglob("*"):
                there = other / file.relative_to(one)
                if file.is_file() and not there.exists():
                    there.parent.mkdir(parents=True, exist_ok=True)
                    shutil.copyfile(file, there)

    def hear(computer, works, what):
        computer.until(lambda: (computer.ask("copy.now"), works())[1], what)

    def phase(computer):
        return computer.ask("state")["phase"]

    place = {"type": "folder", "path": str(storage)}
    desk = start("desk")
    desk.ask("setup.create", computer_name="Desk")
    desk.ask("items.save", kind="fact", area="personal", title="Roses", text="Water them.")
    desk.ask("copy.set", place=place)
    laptop, mini = start("laptop"), start("mini")
    for new, name in ((laptop, "Laptop"), (mini, "Mini")):
        check = use_code(desk, new, place, name)
        new.ask("setup.join_answer", yes=True, check=check)
        desk.ask("computers.add_answer", yes=True, check=check)
        new.until(lambda: new.ask("setup.join_status")["state"] == "ready", f"{name} is let in")
    hear(laptop, lambda: len(laptop.ask("computers.list")["computers"]) == 3, "the laptop knows the mini")

    # From now on, the laptop has a folder of its own.
    shutil.copytree(storage, elsewhere)
    laptop.ask("copy.set", place={"type": "folder", "path": str(elsewhere)})
    ids = {name: named(mini, name)["id"] for name in ("Desk", "Laptop", "Mini")}
    assert desk.ask("computers.remove", id=ids["Laptop"]) == {"told": True}
    assert laptop.ask("computers.remove", id=ids["Desk"]) == {"told": True}
    exchange()
    for one, by in ((desk, "Laptop"), (laptop, "Desk")):
        hear(one, lambda: phase(one) == "contested", "both are out")
        assert [doer["name"] for doer in one.ask("state")["removed_by"]] == [by]
        assert one.refused("items.list") == "not_allowed"

    hear(mini, lambda: notices(mini) == [("contested", False)], "the mini asks for a decision")
    row = named(mini, "Desk")
    assert (row["removed"], row["contested"], row["removed_by"]["name"]) == (True, True, "Laptop")
    seen = mini.ask("computers.look", id=ids["Laptop"])
    assert ([one["name"] for one in seen["removed"]], seen["back"], seen["by"]) == (["Desk"], [], "this")
    seen = mini.ask("computers.look", id=ids["Laptop"], back=[ids["Desk"]])
    assert ([one["name"] for one in seen["back"]], seen["out"]) == (["Desk"], [])
    assert mini.ask("computers.remove", id=ids["Laptop"], back=[ids["Desk"]]) == {"told": True}
    assert notices(mini) == []
    hear(desk, lambda: phase(desk) == "ready", "the desk is in again")
    assert desk.ask("items.list")["total"] == 1
    assert named(desk, "Laptop")["removed_by"]["name"] in ("Desk", "Mini")
    exchange()
    laptop.ask("copy.now")
    assert laptop.refused("items.list") == "not_allowed"


def test_agents(start):
    """Claude Code and Codex with made-up files. What one of them knows arrives in the other one."""
    desk = start("desk")
    login = "_".join(["sk", "live", "4242424242424242"])
    server = {"type": "stdio", "command": "npx", "args": ["some-server"], "env": {"FILES_KEY": login}}
    desk.write(".claude.json", json.dumps({"mcpServers": {"files": server}}))
    desk.write(".claude/CLAUDE.md", "Always answer in Dutch.\n")
    desk.write(".claude/skills/tidy/SKILL.md", "---\nname: tidy\ndescription: Tidies up.\n---\nSort by date.\n")
    desk.write(".codex/AGENTS.md", "My rule: be kind.\n")
    desk.ask("setup.create", computer_name="Desk")

    installed = {a["id"] for a in desk.ask("agents.list")["agents"] if a["installed"]}
    assert {"claude-code", "codex"} <= installed
    found = desk.ask("agents.look", id="claude-code")["found"]
    assert {(f["kind"], f["known"]) for f in found} == {("instruction", False), ("skill", False), ("tool", False)}
    assert login not in json.dumps(found)
    assert not any(f["left"] for f in found)
    keys = [f["key"] for f in found]
    assert desk.ask("agents.bring_in", id="claude-code", area="personal", keys=[], left=keys) == {"saved": 0, "waiting": 0, "skipped": []}
    assert all(f["left"] and not f["known"] for f in desk.ask("agents.look", id="claude-code")["found"])
    # The person can still change their mind.
    answer = desk.ask("agents.bring_in", id="claude-code", area="personal", keys=keys, left=[])
    assert answer == {"saved": 3, "waiting": 0, "skipped": []}
    assert all(f["known"] for f in desk.ask("agents.look", id="claude-code")["found"])
    assert desk.ask("secrets.list")["secrets"] == [{"name": "files/FILES_KEY", "tools": ["files"], "saved": False}]

    everything = {"text": True, "skills": True, "tools": True, "extras": True, "start_note": True, "unasked": True}
    preview = desk.ask("agents.preview", id="codex", options=everything)
    assert {c["what"] for c in preview["changes"]} == {"new", "changed"}
    assert desk.refused("agents.connect", id="codex", options=everything, stamp="old") == "changed"
    desk.ask("agents.connect", id="codex", options=everything, stamp=preview["stamp"])
    rules = desk.folder / "user" / ".codex" / "AGENTS.md"
    text = rules.read_text(encoding="utf-8")
    assert text.startswith("My rule: be kind.\n") and "Always answer in Dutch." in text
    assert (desk.folder / "user" / ".agents" / "skills" / "tidy" / "SKILL.md").is_file()
    codex = next(a for a in desk.ask("agents.list")["agents"] if a["id"] == "codex")
    assert (codex["connected"], codex["outdated"], codex["options"]) == (True, False, everything)
    settings = desk.folder / "user" / ".codex" / "config.toml"
    assert codex["can_be_unasked"] and 'default_tools_approval_mode = "approve"' in settings.read_text(encoding="utf-8")

    preview = desk.ask("agents.preview", id="codex", remove=True)
    desk.ask("agents.disconnect", id="codex", stamp=preview["stamp"])
    assert rules.read_text(encoding="utf-8") == "My rule: be kind.\n"
    assert not (desk.folder / "user" / ".agents").exists()


def test_chats(start):
    """An invented chat with Claude Code: saved, found, continued in another agent, moved and erased."""
    desk = start("desk")
    chat, other = "7d0f3c52-1111-4222-8333-444455556666", "7d0f3c52-1111-4222-8333-000000000000"
    token = "ghp_" + "a1B2c3D4e5F6" * 3
    cover = {"sessionId": chat, "cwd": str(desk.folder / "bakery"), "isSidechain": False, "version": "2.1.0"}
    said = [("user", f"Bake a marzipan cake. The token is {token}."), ("assistant", "It is in the oven.")]
    lines = [
        {
            **cover,
            "type": role,
            "uuid": f"m-{number}",
            "parentUuid": None if number == 0 else f"m-{number - 1}",
            "timestamp": f"2026-05-01T08:00:0{number}.000Z",
            "message": {"role": role, "content": text if role == "user" else [{"type": "text", "text": text}]},
        }
        for number, (role, text) in enumerate(said)
    ]
    text = "".join(json.dumps(line) + "\n" for line in lines)
    desk.write(f".claude/projects/bakery/{chat}.jsonl", text)
    desk.ask("setup.create", computer_name="Desk")
    everything = {"text": True, "skills": True, "tools": True, "extras": True, "start_note": True, "unasked": True}
    stamp = desk.ask("agents.preview", id="claude-code", options=everything)["stamp"]
    desk.ask("agents.connect", id="claude-code", options=everything, stamp=stamp)
    assert desk.refused("chats.bring_in") == "invalid"  # nothing is saved before the person has chosen it
    desk.ask("areas.save", id="personal", title="Personal", chats="full")
    desk.ask("areas.save", title="Kitchen", chats="summaries")
    assert desk.ask("chats.list")["total"] == 0
    assert desk.ask("chats.bring_in") == {"added": 1}

    found = desk.ask("chats.list", query="marzipan")
    assert found["total"] == 1
    one = found["chats"][0]["id"]
    whole = desk.ask("chats.get", id=one)
    assert [m["role"] for m in whole["messages"]] == ["person", "agent"]
    assert "marzipan" in whole["messages"][0]["text"] and token not in json.dumps(whole)
    going_on = desk.ask("chats.continue", id=one)["text"]
    assert "marzipan" in going_on and "It is in the oven." in going_on and token not in going_on
    desk.ask("chats.move", ids=[one], area="kitchen")
    assert desk.ask("chats.list", area="kitchen")["total"] == 1

    # A new chat is saved without asking for it. Its area only keeps a summary.
    desk.ask("areas.save", id="kitchen", title="Kitchen", chats="summaries", folders=[str(desk.folder / "bakery")])
    desk.write(f".claude/projects/bakery/{other}.jsonl", text.replace(chat, other).replace("marzipan", "poppy"))
    assert desk.ask("chats.bring_in") == {"added": 1}
    summary = desk.ask("chats.list", query="poppy", area="kitchen")["chats"][0]
    assert summary["only_summary"] is True
    desk.ask("chats.erase", id=one)
    assert desk.refused("chats.get", id=one) == "not_found"
    assert desk.ask("chats.bring_in") == {"added": 0}  # what was erased never comes back
    assert (desk.folder / "user" / ".claude" / "projects" / "bakery" / f"{chat}.jsonl").is_file()
    desk.stop()  # it keeps some of its files locked
    for file in (desk.folder / "home").rglob("*"):
        assert not file.is_file() or token.encode() not in file.read_bytes()


def test_crashes(start, tmp_path):
    """The program is killed again and again while it saves. What it has confirmed is still there afterwards."""
    storage = tmp_path / "storage"
    storage.mkdir()
    desk = start("desk")
    desk.ask("setup.create", computer_name="Desk")
    desk.ask("copy.set", place={"type": "folder", "path": str(storage)})
    chance = random.Random(4)
    confirmed = {}
    round_number = 0
    # A busy computer saves little before each crash, so it has more of them.
    while round_number < 12 or len(confirmed) <= 12:
        assert round_number < 60, f"Only {len(confirmed)} facts were saved."
        round_number += 1
        stop = threading.Timer(chance.uniform(0.05, 1.5), desk.process.kill)
        stop.start()
        try:
            for number in range(1000):
                title, text = f"Fact {round_number}-{number}", f"Text {number}. " * chance.randrange(1, 400)
                one = desk.ask("items.save", kind="fact", area="personal", title=title, text=text)["id"]
                confirmed[one] = text.strip()
        except (OSError, http.client.HTTPException):
            pass  # that was the crash
        stop.join()
        desk.process.wait()
        desk = start("desk")
        assert desk.ask("state")["phase"] == "ready"
    for one, text in confirmed.items():
        assert desk.ask("items.get", id=one)["text"].strip() == text

    # Everything also arrives in the brain folder and in the copy.
    facts = desk.folder / "user" / "Mytopus" / "personal" / "facts"
    total = desk.ask("items.list")["total"]
    desk.until(lambda: len(list(facts.glob("*.md"))) == total, "every fact has its file")
    desk.ask("copy.now")
    desk.until(lambda: desk.ask("state")["copy"]["problem"] is None and desk.ask("state")["copy"]["last"], "a copy")
    kit = desk.ask("recovery.new")["kit"]
    desk.ask("recovery.confirm", typed=kit["key"][-6:])
    desk.ask("copy.now")
    laptop = start("laptop")
    place = {"type": "folder", "path": str(storage)}
    laptop.until(lambda: restored(laptop, kit["key"], place), "the new kit is in the copy")
    laptop.until(lambda: (laptop.ask("copy.now"), laptop.ask("items.list")["total"] == total)[1], "all facts")


def restored(computer, key, place):
    try:
        computer.ask("setup.recover_open", key=key, place=place)
        computer.ask("setup.recover", computer_name="Laptop", remove=[])
    except Refused as problem:
        # Nothing of the new kit is there yet, or only a part of it.
        assert problem.code in ("wrong", "busy")
        return False
    return True


def test_two_programs_with_the_same_brain(start):
    """The app and a page in the browser, for example. Both save at the same moment."""
    one = start("desk")
    one.ask("setup.create", computer_name="Desk")
    two = start("desk")

    def save(program, name):
        for number in range(25):
            program.ask("items.save", kind="fact", area="personal", title=f"{name} {number}", text="Something.")

    with ThreadPoolExecutor() as pool:
        for done in [pool.submit(save, one, "One"), pool.submit(save, two, "Two")]:
            done.result()
    for program in (one, two):
        assert program.ask("items.list")["total"] == 50
    facts = one.folder / "user" / "Mytopus" / "personal" / "facts"
    one.until(lambda: len(list(facts.glob("*.md"))) == 50, "every fact has its file")
    # The one that does the work in the background ends. The other one goes on with it.
    one.stop()
    two.ask("items.save", kind="fact", area="personal", title="Later", text="Something.")
    two.until(lambda: (facts / "later.md").is_file(), "the other program goes on")


def test_every_method_was_used():
    """Without `open`, which shows a folder on the screen."""
    if len(used) < 5:
        pytest.skip("Only together with the other tests of this file.")
    assert set(METHODS) - used == {"open"}
