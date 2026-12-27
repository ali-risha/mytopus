"""The pretend program keeps to the contract itself, in every set of invented data. These tests need no browser."""

import re
import socket
from pathlib import Path

import pytest

from mock.contract import ERROR_CODES, METHODS, check_answer, check_request, differences
from mock.data import GOOGLE_DRIVE, SCENES, friendly, new, quarrel
from mock.program import EVERYTHING, NOTHING, USUAL_WAYS, Problem
from mock.proof import digest, prove
from mock.server import Server

CONTRACT = Path(__file__).resolve().parents[2] / "docs" / "app-api.md"
FOLDER = {"type": "folder", "path": "D:\\Somewhere"}


def test_every_method_of_the_document_is_known():
    """The tables of methods in docs/app-api.md and the shapes in contract.py name the same methods."""
    text = CONTRACT.read_text(encoding="utf-8")
    tables = re.findall(r"^\| Method \|.*\n((?:\|.*\n)+)", text, re.MULTILINE)
    assert tables, "The document has no tables of methods any more, so this test must be changed."
    in_document = set(re.findall(r"^\|\s*`([a-z]+(?:\.[a-z_]+)?)`", "".join(tables), re.MULTILINE))
    assert set(METHODS) == in_document


def test_every_error_code_of_the_document_is_known():
    text = CONTRACT.read_text(encoding="utf-8")
    missing = {code for code in ERROR_CODES if f"`{code}`" not in text}
    assert not missing


@pytest.mark.parametrize("scene", SCENES)
def test_all_answers_fit_the_contract(scene):
    program = SCENES[scene]()
    calls = [("state", {}), ("setup.look", {}), ("settings.get", {}), ("copy.check", {"place": FOLDER})]
    if program.phase == "ready":
        calls += [
            ("items.list", {}),
            ("items.list", {"limit": 200, "offset": 30, "query": "a"}),
            ("items.list", {"deleted": True}),
            ("waiting.list", {}),
            ("activity.list", {}),
            ("areas.list", {}),
            ("agents.list", {}),
            ("secrets.list", {}),
            ("tasks.list", {}),
            ("chats.list", {}),
            ("chats.list", {"query": "a", "limit": 5}),
            ("computers.list", {}),
            ("copy.get", {}),
            ("export", {"path": "D:\\Export"}),
            ("open", {"what": "brain_folder"}),
        ]
        # The settings of an area have no page of their own in the memory.
        some = [(item_id, item) for item_id, item in program.items.items() if item["kind"] != "area"][:40]
        items = [("items.get", {"id": item_id}) for item_id, _ in some]
        versions = [("items.version", {"id": item_id, "version": item["versions"][-1]["version"]}) for item_id, item in some]
        chats = [("chats.get", {"id": chat_id}) for chat_id in program.chats]
        texts = [("chats.continue", {"id": chat_id}) for chat_id in program.chats]
        previews = [("agents.preview", {"id": one["id"]}) for one in program.agents if not (one["connected"] and one["options"] is None)]
        looks = [("agents.look", {"id": one["id"]}) for one in program.agents]
        calls += items + versions + chats + texts + previews + looks
    for method, params in calls:
        program.call(method, params)
    assert program.complaints == []


def a_custom_agent(program):
    """Add an agent with its folder, connect it, look at it, and take it away again."""
    one = program.call("agents.other", {"name": "Garden helper", "folder": "D:\\Garden"})["id"]
    shown = next(a for a in program.call("agents.list", {})["agents"] if a["id"] == one)
    assert (shown["connected"], shown["installed"], shown["folder"], shown["options"]) == (False, True, "D:\\Garden", NOTHING)
    options = {**NOTHING, "text": True}
    preview = program.call("agents.preview", {"id": one, "options": options})
    assert [change["path"] for change in preview["changes"]] == ["D:\\Garden\\AGENTS.md"]
    program.call("agents.connect", {"id": one, "options": options, "stamp": preview["stamp"]})
    program.call("agents.bring_in", {"id": one, "area": "personal", "keys": [], "left": []})
    assert next(a for a in program.call("agents.list", {})["agents"] if a["id"] == one)["reviewed"]
    with pytest.raises(Problem) as problem:
        program.call("agents.forget", {"id": one})
    assert problem.value.body["code"] == "not_allowed"
    program.call("agents.disconnect", {"id": one, "stamp": program.call("agents.preview", {"id": one, "remove": True})["stamp"]})
    program.call("agents.forget", {"id": one})


@pytest.mark.parametrize("folder", ["Garden", "D:\\", "C:\\Users\\sam", "C:\\Users\\sam\\.mytopus\\vault", "C:\\Users\\sam\\.codex\\skills", "D:\\missing"])
def test_folders_that_are_not_for_one_agent(folder):
    program = friendly()
    with pytest.raises(Problem) as problem:
        program.call("agents.other", {"name": "Garden helper", "folder": folder})
    assert problem.value.body["code"] == "invalid"
    assert len(program.agents) == len(friendly().agents)


def test_a_choice_for_one_kind_leaves_the_others():
    program = friendly()
    before = program.call("settings.get", {})["sync"]
    assert before == USUAL_WAYS
    program.call("settings.set", {"sync": {"skills": "auto"}})
    assert program.call("settings.get", {})["sync"] == {**before, "skills": "auto"}


def test_a_whole_life():
    """One after the other: set up, connect, save, approve, move, undo, erase, and so on."""
    program = new()
    kit = program.call("setup.create", {"computer_name": "Laptop"})["kit"]
    with pytest.raises(Problem):
        program.call("recovery.confirm", {"typed": "nothing"})
    program.call("recovery.confirm", {"typed": kit["key"][-6:]})
    assert program.call("recovery.test", {"key": kit["key"]}) == {"works": True, "copy": "off", "problem": None}

    stamp = program.call("agents.preview", {"id": "claude-code"})["stamp"]
    program.call("agents.connect", {"id": "claude-code", "options": EVERYTHING, "stamp": stamp})
    program.call("agents.bring_in", {"id": "claude-code", "area": "personal", "keys": ["a", "d"], "left": ["b"]})
    other = program.call("agents.other", {"name": "Kitchen helper", "folder": None})
    assert program.call("agents.text", {"id": other["id"]}) == other
    program.call("agents.forget", {"id": other["id"]})
    a_custom_agent(program)
    with pytest.raises(Problem) as problem:
        program.call("agents.text", {"id": "codex"})
    assert problem.value.body["code"] == "not_found"

    area = program.call("areas.save", {"title": "Garden", "project": True})["id"]
    one = program.call("items.save", {"kind": "fact", "area": area, "title": "Roses", "text": "Water them."})["id"]
    program.call("items.move", {"ids": [one], "area": "personal"})
    program.call("items.delete", {"ids": [one]})
    program.call("items.restore", {"ids": [one]})
    change = program.call("activity.list", {})["groups"][0]["changes"][0]
    program.call("activity.undo", {"id": change["id"], "version": change["version"]})
    program.call("items.erase", {"id": one})
    program.call("areas.delete", {"id": area, "move_to": "personal"})

    task = program.call("tasks.save", {"area": "personal", "title": "Dig", "text": ""})["id"]
    for state in ("done", "open", "cancelled"):
        program.call("tasks.set", {"id": task, "state": state})

    with pytest.raises(Problem) as problem:
        program.call("computers.add_start", {})
    assert problem.value.body["code"] == "no_copy"
    program.call("copy.set", {"place": FOLDER})
    program.call("copy.now", {})
    assert program.call("recovery.test", {"key": kit["key"]})["copy"] == "works"
    for yes, state, name in ((False, "refused", None), (True, "done", "New laptop")):
        program.call("computers.add_start", {})
        while (shown := program.call("computers.add_status", {}))["state"] != "asking":
            pass
        assert shown["name"] is None
        with pytest.raises(Problem) as problem:
            program.call("computers.add_answer", {"yes": True, "check": "111 111"})
        assert problem.value.body["code"] == "changed"
        end = program.call("computers.add_answer", {"yes": yes, "check": shown["check"]})
        assert end == program.call("computers.add_status", {}) == {"state": state, "name": name, "check": None}
    program.call("computers.remove", {"id": program.computers[-1]["id"]})
    program.call("recovery.new", {})
    program.call("settings.set", {"theme": "dark"})
    memory = program.call("items.list", {})
    fresh = program.call("setup.create", {"computer_name": "Laptop", "take_over": True})["kit"]
    assert fresh["key"] != kit["key"]
    assert program.call("items.list", {}) == memory
    assert [computer["name"] for computer in program.call("computers.list", {})["computers"]] == ["Laptop"]
    assert program.call("copy.get", {})["place"] is None
    assert program.complaints == []


def test_computers_that_shut_out_each_other():
    program = friendly()
    quarrel(program)
    seen = program.call("computers.look", {"id": "computer-4"})
    assert (seen["out"], seen["back"], seen["changes"], seen["by"]) == ([], [], 0, "this")
    seen = program.call("computers.look", {"id": "computer-4", "back": ["computer-2"]})
    assert ([one["name"] for one in seen["out"]], seen["changes"]) == (["Phone"], 3)
    for wrong in ({"id": "nobody"}, {"id": "computer-4", "back": ["computer-3"]}):
        with pytest.raises(Problem):
            program.call("computers.remove", wrong)
    assert program.call("computers.remove", {"id": "computer-4", "back": ["computer-2"]}) == {"told": True}
    computers = program.call("computers.list", {})["computers"]
    assert {one["name"] for one in computers if one["removed"]} == {"Old laptop", "Tablet", "Phone"}
    assert not any(one["contested"] for one in computers)
    assert program.call("state", {})["notices"] == []
    assert program.complaints == []


@pytest.mark.parametrize("phase", ["removed", "contested"])
def test_a_computer_that_is_shut_out(phase):
    program = friendly()
    program.phase = phase
    program.after_a_look = [phase, "ready"]
    state = program.call("state", {})
    assert (state["removed_by"][0]["name"], state["computer"], state["copy"]["on"]) == ("Desktop", None, True)
    with pytest.raises(Problem) as problem:
        program.call("items.list", {})
    assert problem.value.body["code"] == "not_allowed"
    assert program.call("computers.look", {"id": "computer-2"})["by"] == "kit"
    for expected in (phase, "ready"):
        program.call("copy.now", {})
        assert program.call("state", {})["phase"] == expected
    assert program.call("state", {})["removed_by"] == []
    assert program.complaints == []


def test_answers_that_do_not_fit_together():
    program = new()
    laptop, desktop = program.old_computers
    laptop["removed_by"], laptop["removed"] = {"id": desktop["id"], "name": "Desktop", "at": program.now()}, True
    program.old_computers, program.old_removed = [desktop], [laptop]
    place = {"type": "folder", "path": GOOGLE_DRIVE}
    found = program.call("setup.recover_open", {"key": program.key, "place": place})
    assert ([one["name"] for one in found["computers"]], [one["name"] for one in found["removed"]]) == (["Desktop"], ["Laptop"])
    with pytest.raises(Problem) as problem:
        program.call("setup.recover", {"computer_name": "New", "remove": [], "back": [laptop["id"]]})
    assert (problem.value.body["code"], program.phase) == ("invalid", "new")
    program.call("setup.recover", {"computer_name": "New", "remove": [desktop["id"]], "back": [laptop["id"]]})
    assert {one["name"] for one in program.computers if not one["removed"]} == {"New", "Laptop"}
    assert program.complaints == []


def test_a_no_right_after_a_yes():
    program = friendly()
    program.call("computers.add_start", {})
    while (shown := program.call("computers.add_status", {}))["state"] != "asking":
        pass
    program.call("computers.add_answer", {"yes": True, "check": shown["check"]})
    assert not program.computers[-1]["removed"]
    end = {"state": "withdrawn", "name": "New laptop", "check": None}
    assert program.call("computers.add_answer", {"yes": False}) == end == program.call("computers.add_answer", {"yes": False})
    assert program.computers[-1]["removed"]

    # On the new computer, it is too late as soon as that one has the brain.
    program = new()
    program.call("setup.join_start", {"code": "0" * 25, "place": {"type": "folder", "path": GOOGLE_DRIVE}, "computer_name": "Desk"})
    program.join_left = ["asking"]
    program.call("setup.join_answer", {"yes": True, "check": program.call("setup.join_status", {})["check"]})
    while program.call("setup.join_status", {})["state"] != "ready":
        pass
    with pytest.raises(Problem) as problem:
        program.call("setup.join_answer", {"yes": False})
    assert (problem.value.body["code"], program.phase, program.computer["name"]) == ("exists", "ready", "Desk")
    assert program.complaints == []


def test_decisions():
    program = friendly()
    waiting = program.call("waiting.list", {})
    first, second = waiting["items"][:2]
    program.call("waiting.approve", {"id": first["id"], "version": first["version"], "text": "My wording"})
    program.call("waiting.reject", {"id": second["id"], "version": second["version"]})
    choice = waiting["choices"][0]
    program.call("waiting.choose", {"id": choice["id"], "version": choice["versions"][0]["version"]})
    program.call("activity.undo_chat", {"agent": "codex", "session": "chat-c"})
    chat = next(iter(program.chats))
    program.call("chats.move", {"ids": [chat], "area": "personal"})
    program.call("chats.erase", {"id": chat})
    program.call("chats.bring_in", {})
    program.call("secrets.set", {"name": "SHOP_KEY", "value": "invented"})
    program.call("secrets.delete", {"name": "SHOP_KEY"})
    assert program.complaints == []


def test_a_new_server_has_to_be_confirmed():
    program = friendly()
    place = {"type": "sftp", "host": "server.example", "port": 22, "user": "sam", "path": "brain"}
    first = program.call("copy.check", {"place": place})
    assert (first["ok"], first["problem"], len(first["server_keys"])) == (False, None, 3)
    wrong = program.call("copy.check", {"place": place, "trust": "SHA256:something"})
    assert wrong["server_keys"] == first["server_keys"]
    second = program.call("copy.check", {"place": place, "trust": first["server_keys"][1]["fingerprint"]})
    assert (second["ok"], second["server_keys"]) == (True, [])
    program.servers["server.example"] = [{"kind": "ED25519", "fingerprint": "SHA256:another"}]
    third = program.call("copy.check", {"place": place})
    assert (third["ok"], third["problem"]["code"], len(third["server_keys"])) == (False, "changed", 1)
    assert program.complaints == []
    program.call("copy.set", {"place": place})
    assert program.complaints, "The screens may not use a server that nobody confirmed."


def test_it_notices_what_is_not_in_the_contract():
    program = friendly()
    for method, params in [("items.rename", {}), ("items.get", {}), ("items.get", {"id": "item-1", "more": True}), ("state", {"x": 1})]:
        program.complaints.clear()
        with pytest.raises(Problem):
            program.call(method, params)
        assert program.complaints, method


def test_the_shapes_find_mistakes():
    assert check_request("items.delete", {"ids": "item-1"})
    assert check_request("copy.set", {"place": {"type": "webdav", "url": "https://x", "user": "sam"}})
    assert check_request("agents.connect", {"id": "x", "stamp": "y", "options": {"text": True}})
    assert check_answer("chats.erase", {"done": True})
    assert differences("number", True)
    assert not check_request("copy.set", {"place": None})


@pytest.mark.parametrize("body, refused", [(b"{", []), (b"[]", [(400, "/key")])])
def test_a_request_that_is_cut_off_is_not_a_forged_one(body, refused):
    """Browsers end what a page is still sending when somebody loads it again."""
    with Server(friendly()) as server:
        code = server.address.partition("=")[2]
        head = {
            "Content-Type": "application/json",
            "Content-Length": 2,
            "X-Mytopus-Value": "x",
            "X-Mytopus-Body": digest(b"{}"),
            "X-Mytopus-Proof": prove(code, "request", "x", "/key", digest(b"{}")),
        }
        lines = ["POST /key HTTP/1.1", "Host: x", *(f"{name}: {value}" for name, value in head.items()), "", ""]
        with socket.create_connection(server.server_address) as page:
            page.sendall("\r\n".join(lines).encode() + body)
            page.shutdown(socket.SHUT_WR)
            page.recv(1000)
        assert server.refused == refused
