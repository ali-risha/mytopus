"""A pretend Mytopus program: it answers like the real one, but everything lives in memory and is invented.

It keeps to docs/app-api.md strictly. A request that is not in the contract is refused and written to `complaints`,
and the tests fail when that list is not empty.
"""

import base64
import contextlib
import difflib
import hashlib
import json
import random
import re
import threading
import time

from .contract import ERROR_CODES, INCOMING_KINDS, METHODS, check_answer, check_request

MINUTE = 60_000
HOUR = 60 * MINUTE
DAY = 24 * HOUR
PAUSE = 6 * HOUR  # changes that are further apart don't belong together
KEY_START = "-".join(["AGE", "SECRET", "KEY", "PQ", "1"])
KEY_LETTERS = "QPZRY9X8GF2TVDW0S3JN54KHCE6MUA7L"
KEY_LENGTH = 58
CODE_LETTERS = "0123456789ABCDEFGHJKMNPQRSTVWXYZ"
# What the program says when it can't open the brain. It comes as the only notice of the state.
CLOSED = {
    "locked": ("The keychain of this computer can't be used right now: it is locked.", "Unlock it or restart the computer, then try again."),
    "removed": ("This computer was removed from the brain.", "To use it here again, add this computer from another one."),
    "contested": (
        "This computer is shut out until you decide.",
        "It was removed by a computer that was removed itself, and Mytopus can't tell which of them is still yours. Open Mytopus on another one"
        " of your computers, and remove the wrong one there. If you have no other one, use your recovery kit. If you have decided already, and"
        " not for this computer, it stays shut out until you add it again.",
    ),
    "damaged": (
        "The brain on this computer is damaged. This file can't be read: C:\\Users\\sam\\.mytopus\\vault\\genesis.json.",
        "Your other computers and the encrypted copy are not affected. You can set up this computer again from there.",
    ),
    "newer": ("The brain was changed by a newer Mytopus. Please update Mytopus on this computer.", None),
}

# Another computer has shut this one out. The brain is here, but it can only be looked at.
SHUT_OUT = ("removed", "contested")
WHEN_SHUT_OUT = {"computers.list", "computers.look", "computers.remove", "copy.now"}

EVERYTHING = {"text": True, "skills": True, "tools": True, "extras": True, "start_note": True, "unasked": True}
NOTHING = dict.fromkeys(EVERYTHING, False)
# What agents learned about the person comes in by itself, everything else waits for an OK.
USUAL_WAYS = {**dict.fromkeys(INCOMING_KINDS, "ask"), "facts": "auto"}
HOME = "C:\\Users\\sam"


class Problem(Exception):
    """An error as the contract describes it."""

    def __init__(self, code, message, hint=None):
        super().__init__(message)
        assert code in ERROR_CODES, code
        self.body = {"code": code, "message": message, "hint": hint}


OTHER_BRAIN = Problem("other_brain", "This place already has the brain of somebody else, or an older one of yours.", "Choose another place, or an empty folder.")
OTHER_SERVER = Problem(
    "changed",
    "This server shows another key than before.",
    "Maybe it was set up anew. But somebody could also pretend to be your server. Go on only if its owner or provider names you the new key.",
)


NOT_JOINING = Problem("not_ready", "This computer is not joining a brain.", "Enter the code from your other computer again.")
NOT_OPENED = Problem("not_ready", "No brain was opened with a recovery kit.", "Enter your recovery key again.")
NO_CODE = Problem("changed", "This code can't be used any more.", "Start again to get a new code.")
OTHER_NUMBER = Problem("changed", "This is not the number that is shown now.", "Compare the numbers on both computers once more.")
TOO_LATE = Problem("exists", "This computer is already a part of the brain.", "If you don't want that, remove it on another one.")


def person(computer="Laptop"):
    return {"who": "person", "agent": None, "agent_name": None, "session": None, "computer": computer}


def agent(agent_id, name, session=None, computer="Laptop", who="agent"):
    return {"who": who, "agent": agent_id, "agent_name": name, "session": session, "computer": computer}


def preview(kind, text):
    """The first words that say something: the description of a skill, and what a tool connection starts."""
    if kind == "skill" and (found := re.search(r"^description: (.+)$", text, re.MULTILINE)):
        text = found[1]
    if kind == "tool":
        with contextlib.suppress(ValueError, TypeError, KeyError):
            tool = json.loads(text)
            text = " ".join([tool["command"], *tool["args"]])
    return text[:200]


def next_of(answers):
    """The next one of the prepared answers. The last one stays."""
    return answers.pop(0) if len(answers) > 1 else answers[0]


def changed_lines(old, new):
    """The lines of a Diff: what is the same is left out, except for three lines around every change."""
    a, b = old.split("\n") if old else [], new.split("\n") if new else []
    if not a:
        return [{"t": "+", "s": line} for line in b]
    if not b:
        return [{"t": "-", "s": line} for line in a]
    out = []
    for group in difflib.SequenceMatcher(None, a, b).get_grouped_opcodes(3):
        if group[0][1] > 0:
            out.append({"t": "…", "s": ""})
        for tag, i1, i2, j1, j2 in group:
            if tag == "equal":
                out += [{"t": " ", "s": line} for line in a[i1:i2]]
            else:
                out += [{"t": "-", "s": line} for line in a[i1:i2]]
                out += [{"t": "+", "s": line} for line in b[j1:j2]]
        last = group[-1][2]
    if out and last < len(a):
        out.append({"t": "…", "s": ""})
    return out


def pretend_qr(text):
    """A picture that looks like a QR code. The real program draws a real one."""
    size = 33
    dice = random.Random(text)
    dark = {(x, y) for x in range(size) for y in range(size) if dice.random() < 0.48}
    for left, top in ((0, 0), (size - 7, 0), (0, size - 7)):
        for x in range(-1, 8):
            for y in range(-1, 8):
                spot = (left + x, top + y)
                ring = max(abs(x - 3), abs(y - 3))
                dark.discard(spot)
                if ring in (0, 1, 3) and 0 <= spot[0] < size and 0 <= spot[1] < size:
                    dark.add(spot)
    path = "".join(f"M{x + 2} {y + 2}h1v1h-1z" for x, y in sorted(dark))
    side = size + 4
    return (
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {side} {side}" shape-rendering="crispEdges">'
        f'<path fill="#fff" d="M0 0h{side}v{side}H0z"/><path d="{path}"/></svg>'
    )


def pretend_server_key(kind, host):
    """The fingerprint that an SSH server shows for one kind of key."""
    digest = hashlib.sha256(f"{kind} {host}".encode()).digest()
    return {"kind": kind, "fingerprint": "SHA256:" + base64.b64encode(digest).decode().rstrip("=")}


class Program:
    def __init__(self):
        self.lock = threading.RLock()
        self.dice = random.Random()
        self.calls = []  # every request: (method, params)
        self.complaints = []  # what was not as in the contract
        self.problems = []  # every error that was answered: (method, code)
        self.errors = {}  # method: list of problems, one is used up by each call
        self.always = {}  # method: problem for every call
        self.slow = {}  # method: seconds
        self.count = 0

        self.version = "0.1.0"
        self.os = "windows"
        self.phase = "ready"
        self.revision = 1
        self.computer = {"id": "computer-1", "name": "Laptop"}
        self.again = False  # whether this computer may be set up again although its brain works
        self.kit_saved = True
        self.before_setup = {name for name in METHODS if name in ("state", "notices.close", "copy.check", "agents.disconnect_all") or name.startswith(("setup.", "settings."))}
        self.notices = []
        self.brain_folder = "C:\\Users\\sam\\Mytopus"
        self.data_folder = "C:\\Users\\sam\\.mytopus"
        self.keychain = "system"
        self.settings = {"theme": "system", "language": "en", "approve_on_each_computer": False, "sync": dict(USUAL_WAYS)}

        self.items = {}
        self.log = []
        self.areas = [self.new_area("personal", "Personal", all_agents=True, built_in=True)]
        self.agents = []
        self.connect_notes = []
        self.secrets = []  # name, tools, value or None
        self.known = {}  # agent id: what the agent already knows
        self.chats = {}
        self.warnings = []
        self.computers = [self.new_computer("computer-1", "Laptop", added=self.ago(90 * DAY), this=True)]
        self.removed_by = []  # who has shut out this computer
        # id of a computer: what it did to others, as far as it is not nothing. "out" and "changes" are what is lost if a
        # computer that it had removed is in again.
        self.deeds = {}
        self.signs = ""  # who has to sign a removal, if it is not as usual. None if nobody can.
        self.told = True  # whether the other computers hear of a change at once
        self.after_a_look = []  # the phases in which this computer is after each look at the storage
        self.key = self.new_key()
        self.next_key = None
        self.old_computers = []  # what the recovery kit finds in the copy
        self.old_removed = []  # those of them that were shut out before
        self.missing = [[]]  # whose changes have not all arrived there, for one look after the other
        self.unread = [False]  # whether there are files that can't be read yet, also for one look after the other
        self.opened = None  # the place of the copy that the kit has opened
        self.loss = 0  # so many changes don't count any more if somebody comes in again
        self.kit_problem = None  # why the kit can't open the copy

        self.place = None
        self.place_label = None
        self.copied = None
        self.copy_busy_until = 0
        self.copy_problem = None
        self.suggestions = []
        self.brains = {}  # folder or address: "same" or "other"
        self.servers = {}  # name of an SSH server: the keys that it shows
        self.trusted = {}  # name of an SSH server: the fingerprint that the person said yes to

        self.number = "048 213"  # what both computers show before a new one gets in
        self.join_answers = ["waiting", "asking"]
        self.join_after_yes = ["waiting", "ready"]  # the person still has to say yes on the other computer
        self.joining = None
        self.has_joined = False
        self.join_agreed = False
        self.add_answers = [("waiting", None), ("asking", "New laptop")]
        self.add_now = None
        self.add_until = 0
        self.still_seen = []
        # Things that say the same, and that the person keeps all the same.
        self.kept_doubles = []
        self.stamp = 0

    # ---- helpers for the invented data ----

    @staticmethod
    def now():
        return int(time.time() * 1000)

    def ago(self, span):
        return self.now() - int(span)

    def new_id(self, name):
        self.count += 1
        return f"{name}-{self.count}"

    @staticmethod
    def new_other(agent_id, name, last_used=None):
        """An agent whose files Mytopus does not know. The person connected it by hand."""
        return {
            "id": agent_id,
            "name": name,
            "installed": True,
            "connected": True,
            "reviewed": False,
            "folder": None,
            "options": None,
            "can_be_unasked": False,
            "last_used": last_used,
            "outdated": False,
            "notes": [],
            "left_out": [],
            "problem": None,
            "changes": [],
        }

    @staticmethod
    def new_custom(agent_id, name, folder, connected=False):
        """An agent that Mytopus does not know, with its folder. Mytopus reads everything in there."""
        return {
            **Program.new_other(agent_id, name),
            "connected": connected,
            "folder": folder,
            "options": dict(NOTHING),
            "changes": [
                {"part": "text", "path": f"{folder}\\AGENTS.md", "why": "Your rules and most useful facts, between two marker lines.", "what": "new", "lines": [{"t": "+", "s": "## What to know about me"}]},
                {"part": "skills", "path": f"{folder}\\skills\\check-a-page\\SKILL.md", "why": "A copy of your skill “Check a page”.", "what": "new", "lines": [{"t": "+", "s": "# Check a page"}]},
            ],
        }

    def new_key(self):
        return KEY_START + "".join(self.dice.choice(KEY_LETTERS) for _ in range(KEY_LENGTH))

    @staticmethod
    def new_area(area_id, title, all_agents=False, agents=(), chats="nothing", folders=(), built_in=False):
        return {
            "id": area_id,
            "title": title,
            "all_agents": all_agents,
            "agents": list(agents),
            "chats": chats,
            "folders": list(folders),
            "built_in": built_in,
        }

    @staticmethod
    def new_computer(computer_id, name, added, last_seen=None, this=False, added_by=None, removed_by=None, contested=False):
        """Somebody who has done something is (id, name, time). Without a name it is a recovery kit."""

        def doer(one):
            return one and dict(zip(("id", "name", "at"), one))

        return {
            "id": computer_id,
            "name": name,
            "this": this,
            "added": added,
            "added_by": doer(added_by),
            "last_seen": Program.now() if this else last_seen,
            "removed": removed_by is not None,
            "removed_by": doer(removed_by),
            "contested": contested,
        }

    def add(self, kind, area, title, text, by=None, at=None, tags=(), files=(), fields=None, waiting=False, reasons=(), logged=True, source=None):
        """A new item. Returns its id."""
        item_id = self.new_id("item")
        self.items[item_id] = {"kind": kind, "fields": dict(fields or {}), "versions": [], "current": None, "choice": []}
        self.put(item_id, by or person(), at, "created", waiting, reasons, logged, source, title=title, text=text, area=area, tags=list(tags), files=[dict(f) for f in files])
        return item_id

    def put(self, item_id, by, at=None, what="changed", waiting=False, reasons=(), logged=True, source=None, **content):
        """A new version of an item. Returns the id of the version."""
        item = self.items[item_id]
        before = self.shown(item) if item["versions"] else {}
        version = {
            "title": "",
            "text": "",
            "area": "personal",
            "tags": [],
            "files": [],
            **{name: before[name] for name in ("title", "text", "area", "tags", "files") if name in before},
            **content,
            "version": self.new_id("version"),
            "at": self.now() if at is None else at,
            "by": by,
            "what": what,
            "waiting": waiting,
            "rejected": False,
            "reasons": list(reasons),
            "source": source,
            "undone": False,
            "before": item["current"],
        }
        item["versions"].append(version)
        if not waiting:
            item["current"] = version["version"]
            if logged:
                self.log.append((version["at"], item_id, version["version"]))
        self.revision += 1
        return version["version"]

    def add_chat(self, agent_id, name, title, messages, area="personal", folder=None, started=None, only_summary=False, computer="Laptop", has_times=True):
        chat_id = self.new_id("chat")
        started = self.ago(2 * HOUR) if started is None else started
        lines = []
        for i, message in enumerate(messages):
            role, text, *tool = message
            lines.append({"role": role, "text": text, "at": started + i * 40_000 if has_times else None, "tool": tool[0] if tool else None})
        self.chats[chat_id] = {
            "id": chat_id,
            "agent": agent_id,
            "agent_name": name,
            "title": title,
            "area": area,
            "folder": folder,
            "started": started if has_times else None,
            "ended": started + len(lines) * 40_000 if has_times else None,
            "only_summary": only_summary,
            "computer": computer,
            "lines": lines,
        }
        return chat_id

    # ---- the one function that the screens use ----

    def call(self, method, params):
        time.sleep(self.slow.get(method, 0))
        with self.lock:
            self.calls.append((method, params))
            wrong = check_request(method, params)
            if wrong:
                self.complaints += wrong
                raise Problem("invalid", "The request makes no sense.")
            try:
                answer = self.answer(method, params)
            except Problem as problem:
                self.problems.append((method, problem.body["code"]))
                raise
            self.complaints += [f"answer: {d}" for d in check_answer(method, answer)]
            return answer

    def answer(self, method, params):
        if self.errors.get(method):
            raise self.errors[method].pop(0)
        if method in self.always:
            raise self.always[method]
        if self.phase in SHUT_OUT and method not in self.before_setup | WHEN_SHUT_OUT:
            raise Problem("not_allowed", *CLOSED[self.phase])
        if self.phase not in ("ready", *SHUT_OUT) and method not in self.before_setup:
            raise Problem("not_ready", "Nothing is set up yet.", "Set up Mytopus first.")
        answer = getattr(self, "do_" + method.replace(".", "_"))(**params)
        return {} if answer is None else answer

    def called(self, method):
        """The requests for one method, for the tests."""
        with self.lock:
            return [params for name, params in self.calls if name == method]

    # ---- start ----

    def do_state(self):
        is_open = self.phase == "ready"
        notices = self.notices
        if not is_open:
            message, hint = CLOSED.get(self.phase, (None, None))
            notices = [{"id": self.phase, "level": "problem", "message": message, "hint": hint, "can_close": False}] if message else []
        has_place = (is_open or self.phase in SHUT_OUT) and self.place is not None
        return {
            "version": self.version,
            "os": self.os,
            "phase": self.phase,
            "revision": self.revision,
            "computer": self.computer if is_open else None,
            "again": is_open and self.again,
            "removed_by": self.removed_by if self.phase in SHUT_OUT else [],
            "waiting": len(self.waiting_versions()) + len(self.choices()) + len(self.doubles()) if is_open else 0,
            "kit_saved": is_open and self.kit_saved,
            "copy": {
                "on": has_place,
                "label": self.place_label if has_place else None,
                "last": self.copied if has_place else None,
                "busy": has_place and self.now() < self.copy_busy_until,
                "problem": self.copy_problem if has_place else None,
            },
            "notices": notices,
        }

    def do_notices_close(self, id):
        self.notices = [notice for notice in self.notices if notice["id"] != id or not notice["can_close"]]
        self.revision += 1

    def do_setup_look(self):
        known = [a for a in self.agents if a["folder"] is None and not (a["connected"] and a["options"] is None)]
        return {
            "computer_name": "Sam's laptop",
            "brain_folder": self.brain_folder,
            "keychain": self.keychain,
            "agents": [{key: a[key] for key in ("id", "name", "installed", "can_be_unasked", "options")} for a in known],
            "places": self.suggestions,
        }

    def start(self, computer_name):
        if not computer_name.strip():
            raise Problem("invalid", "The computer needs a name.", "Type a name, for example Laptop.")
        self.phase = "ready"
        self.again = False
        self.revision += 1
        # Also if this computer had a brain before, it is a new one for the brain that it gets now.
        self.computer = {"id": self.new_id("computer"), "name": computer_name}
        self.computers = [self.new_computer(self.computer["id"], computer_name, added=self.now(), this=True)]

    def may_set_up(self, put_aside):
        if self.phase == "ready" and not (put_aside and self.again):
            raise Problem("exists", "There is already a brain on this computer.")
        if self.phase == "newer" or (self.phase in ("locked", "damaged") and not put_aside):
            raise Problem("internal", *CLOSED[self.phase])

    def do_setup_create(self, computer_name, put_aside=False, take_over=False, without=None):
        if not take_over:
            self.may_set_up(put_aside)
        elif self.phase in CLOSED and self.phase not in SHUT_OUT:
            raise Problem("internal", *CLOSED[self.phase])
        elif self.phase == "new":
            raise Problem("not_ready", "There is no brain on this computer.", "Set up Mytopus in the app first.")
        self.start(computer_name)
        self.kit_saved = False
        self.key = self.next_key = self.new_key()
        self.place = self.place_label = self.copy_problem = None
        return {"kit": self.kit(self.key)}

    @staticmethod
    def read_key(typed):
        """The key in what somebody typed or pasted. The whole text of the kit works too."""
        letters = "".join(typed.split()).upper()
        rest = letters[letters.find(KEY_START) + len(KEY_START) :] if KEY_START in letters else letters
        rest = "".join(c for c in rest if c.isalnum())[:KEY_LENGTH]
        if len(rest) < KEY_LENGTH:
            raise Problem("wrong", "This recovery key is not complete.", "Compare every group with your recovery kit, or paste the whole key.")
        if any(c not in KEY_LETTERS for c in rest):
            raise Problem("wrong", "This recovery key has a typing mistake in it.", "Compare every group with your recovery kit, or paste the whole key.")
        return KEY_START + rest

    def do_setup_recover_open(self, key, place, secret=None, put_aside=False):
        read = self.read_key(key)
        self.may_set_up(put_aside)
        self.need_brain(place, secret)
        if read != self.key:
            raise Problem("wrong", "This recovery kit does not fit the brain in this place.", "Check whether you have a newer recovery kit, or choose another place.")
        self.opened = place
        return {
            "computers": self.old_computers,
            "removed": self.old_removed,
            "missing": next_of(self.missing),
            "incomplete": next_of(self.unread),
        }

    def do_setup_recover_look(self, remove, back=()):
        self.answers(remove, back)
        return {"changes": self.loss if back else 0}

    def answers(self, remove, back):
        if self.opened is None:
            raise NOT_OPENED
        shown = [{one["id"] for one in some} for some in (self.old_computers, self.old_removed)]
        if not (set(remove) <= shown[0] and set(back) <= shown[1]):
            raise Problem("not_found", "This doesn't exist any more.")
        staying = {one["id"] for one in self.old_computers if one["id"] not in remove} | set(back)
        by = {one["removed_by"]["id"] for one in self.old_computers + self.old_removed if one["id"] in staying and one["removed_by"]}
        if by & staying:
            raise Problem(
                "invalid",
                "With these answers, not all computers that you want to keep would be in the brain.",
                "One of them has removed another one. Say that one of these two is gone, and add it again afterwards.",
            )
        return staying

    def do_setup_recover(self, computer_name, remove, back=()):
        staying = self.answers(remove, back)
        self.start(computer_name)
        self.kit_saved = True
        kit = {"id": "kit-1", "name": None, "at": self.now()}
        for computer in self.old_computers + self.old_removed:
            is_out = computer["id"] not in staying
            self.computers.append(
                {**computer, "removed": is_out, "removed_by": (computer["removed_by"] or kit) if is_out else None, "contested": False}
            )
        self.use_place(self.opened)
        self.opened = None

    def do_setup_join_start(self, code, place, computer_name, secret=None, put_aside=False):
        letters = "".join(c for c in code.upper() if c.isalnum())
        if len(letters) != 25 or any(c not in CODE_LETTERS for c in letters):
            raise Problem("wrong", "This code is not complete or has a typing mistake.", "A code has 25 letters and digits. Compare it with the other computer.")
        # The person has to say yes on both computers. So this may also put a brain aside that works.
        if not (self.phase == "ready" and put_aside):
            self.may_set_up(put_aside)
        self.need_brain(place, secret)
        self.joining = (computer_name, place)
        self.has_joined = False
        self.join_left = list(self.join_answers)
        self.join_agreed = False

    def do_setup_join_status(self):
        if self.joining is None:
            raise NOT_JOINING
        state = next_of(self.join_left)
        if state == "ready" and not self.has_joined:
            self.has_joined = True
            self.start(self.joining[0])
            self.kit_saved = True
            self.use_place(self.joining[1])
        is_known = state == "asking" or (state == "waiting" and self.join_agreed)
        return {"state": state, "check": self.number if is_known else None}

    def do_setup_join_answer(self, yes, check=None):
        """A no always counts, or the answer says that it came too late."""
        if self.joining is None or (yes and self.join_left[0] in ("refused", "expired")):
            raise NOT_JOINING
        if self.has_joined:
            raise TOO_LATE
        if not yes:
            self.join_left = ["refused"]
            return
        if check != self.number:
            raise OTHER_NUMBER
        self.join_agreed = True
        self.join_left = list(self.join_after_yes)

    # ---- memory ----

    def version_of(self, item, version):
        for candidate in item["versions"]:
            if candidate["version"] == version:
                return candidate
        raise Problem("not_found", "This version doesn't exist any more.")

    def shown(self, item):
        """The version that a person sees: the current one, or the waiting one of a new item."""
        return self.version_of(item, item["current"]) if item["current"] else item["versions"][-1]

    def find(self, item_id):
        if item_id not in self.items:
            raise Problem("not_found", "This doesn't exist any more.", "It may have been erased on another computer.")
        return self.items[item_id]

    def view(self, item_id):
        item = self.items[item_id]
        now = self.shown(item)
        return {
            "id": item_id,
            "kind": item["kind"],
            "area": now["area"],
            "title": now["title"],
            "preview": preview(item["kind"], now["text"]),
            "tags": now["tags"],
            "at": now["at"],
            "by": now["by"],
            "waiting": any(v["waiting"] for v in item["versions"]),
            "conflict": bool(item["choice"]),
            "deleted": now["what"] == "deleted",
        }

    def do_items_list(self, area=None, kind=None, query=None, deleted=False, offset=0, limit=50):
        words = (query or "").casefold().split()
        found = []
        for item_id, item in reversed(self.items.items()):
            now = self.shown(item)
            if item["kind"] == "area":
                continue
            if (now["what"] == "deleted") != deleted or (area and now["area"] != area) or (kind and item["kind"] != kind):
                continue
            text = f"{now['title']} {now['text']} {' '.join(now['tags'])}".casefold()
            if all(word in text for word in words):
                found.append((now["at"], item_id))
        found.sort(key=lambda entry: entry[0], reverse=True)
        limit = min(limit, 200)
        return {"items": [self.view(item_id) for _, item_id in found[offset : offset + limit]], "total": len(found)}

    def do_items_get(self, id):
        item = self.find(id)
        now = self.shown(item)
        return {
            "item": self.view(id),
            "text": now["text"],
            "files": [
                {"path": f["path"], "size": f.get("size", len((f["text"] or "").encode())), "text": f["text"]} for f in now["files"]
            ],
            "fields": item["fields"],
            "heads": item["choice"] or [now["version"]],
            "versions": [
                {
                    "version": v["version"],
                    "at": v["at"],
                    "by": v["by"],
                    "what": v["what"],
                    "current": v["version"] == item["current"],
                    "waiting": v["waiting"],
                    "rejected": v["rejected"],
                }
                for v in reversed(item["versions"])
            ],
        }

    def diff_of(self, item, version):
        before = self.version_of(item, version["before"]) if version["before"] else {"text": "", "files": []}
        main = "SKILL.md" if item["kind"] == "skill" else None
        out = []
        lines = changed_lines(before["text"], version["text"])
        if lines or not version["files"]:
            out.append({"file": main, "lines": lines})
        old = {f["path"]: f["text"] or "" for f in before["files"]}
        for file in version["files"]:
            if old.get(file["path"]) != file["text"] and file["text"] is not None:
                out.append({"file": file["path"], "lines": changed_lines(old.get(file["path"], ""), file["text"])})
        return out

    def do_items_version(self, id, version):
        item = self.find(id)
        found = self.version_of(item, version)
        return {"title": found["title"], "text": found["text"], "diff": self.diff_of(item, found)}

    def do_items_save(self, kind, area, title, text, id=None, tags=None, files=None, heads=None, even_if_secret=False):
        if not title.strip():
            raise Problem("invalid", "The title is empty.", "Write a short title.")
        if "password:" in text and not even_if_secret:
            raise Problem(
                "secret",
                "This text looks like it has a password in it.",
                "Agents can read what is saved here. Keep passwords in a password manager instead.",
            )
        content = {"title": title, "text": text, "area": area}
        if tags is not None:
            content["tags"] = tags
        if id is None:
            return {"id": self.add(kind, area, title, text, person(), tags=tags or (), files=files or ())}
        item = self.find(id)
        if heads is not None and heads != (item["choice"] or [self.shown(item)["version"]]):
            raise Problem("changed", "Somebody changed this while you were writing.", "Look at the new version, then decide.")
        if files is not None:
            kept = {f["path"]: f for f in self.shown(item)["files"]}
            kept.update({f["path"]: f for f in files})
            content["files"] = list(kept.values())
        item["choice"] = []
        self.put(id, person(), **content)
        return {"id": id}

    def do_items_delete(self, ids):
        for item_id in ids:
            self.find(item_id)
            self.put(item_id, person(), what="deleted")

    def do_items_restore(self, ids):
        for item_id in ids:
            self.find(item_id)
            self.put(item_id, person(), what="changed")

    def do_items_move(self, ids, area):
        self.need_area(area)
        for item_id in ids:
            self.find(item_id)
            self.put(item_id, person(), area=area)

    def do_items_erase(self, id):
        self.find(id)
        del self.items[id]
        self.log = [entry for entry in self.log if entry[1] != id]
        self.revision += 1
        return {"still_seen": self.still_seen}

    # ---- waiting ----

    def waiting_versions(self):
        return [(item_id, v) for item_id, item in self.items.items() for v in item["versions"] if v["waiting"]]

    def choices(self):
        return [item_id for item_id, item in self.items.items() if item["choice"]]

    def do_waiting_list(self):
        items = []
        for item_id, version in self.waiting_versions():
            item = self.items[item_id]
            items.append(
                {
                    "id": item_id,
                    "version": version["version"],
                    "kind": item["kind"],
                    "area": version["area"],
                    "title": version["title"],
                    "by": version["by"],
                    "at": version["at"],
                    "is_new": item["current"] is None,
                    "reasons": version["reasons"],
                    "source": version["source"],
                    "text": version["text"],
                    "diff": self.diff_of(item, version),
                }
            )
        choices = []
        for item_id in self.choices():
            item = self.items[item_id]
            versions = [self.version_of(item, v) for v in item["choice"]]
            choices.append(
                {
                    "id": item_id,
                    "kind": item["kind"],
                    "area": versions[-1]["area"],
                    "title": versions[-1]["title"],
                    "versions": [
                        {"version": v["version"], "by": v["by"], "at": v["at"], "text": v["text"], "diff": self.diff_of(item, v)}
                        for v in versions
                    ],
                }
            )
        return {"items": items, "choices": choices, "doubles": [self.show_double(ids) for ids in self.doubles()]}

    def doubles(self):
        """The ids of things that say the same, the oldest first."""
        same = {}
        for item_id, item in self.items.items():
            waits = any(v["waiting"] for v in item["versions"]) or item["choice"]
            if item["kind"] in ("fact", "instruction", "skill", "tool", "agent-file") and item["current"] and not waits:
                now = self.shown(item)
                name = None if item["kind"] in ("fact", "instruction") else now["title"].lower()
                if now["what"] != "deleted" and now["text"].strip():
                    same.setdefault(repr((item["kind"], now["area"], name, now["text"].strip(), now["tags"], now["files"])), []).append(item_id)
        return [ids for ids in same.values() if len(ids) > 1 and set(ids) not in self.kept_doubles]

    def show_double(self, ids):
        def first(item_id):
            return self.items[item_id]["versions"][0]

        now = {item_id: self.shown(self.items[item_id]) for item_id in ids}
        return {
            "id": ids[0],
            "kind": self.items[ids[0]]["kind"],
            "area": now[ids[0]]["area"],
            "title": now[ids[0]]["title"],
            "text": now[ids[0]]["text"],
            "items": [{"id": i, "title": now[i]["title"], "by": now[i]["by"], "at": first(i)["at"]} for i in ids],
        }

    def do_waiting_keep(self, ids, keep=None):
        if keep is not None and keep not in ids:
            raise Problem("invalid", "Choose one of these to keep.")
        if not any(set(group) == set(ids) for group in self.doubles()):
            raise Problem("changed", "These are not the same any more.", "Look at the list once more.")
        if keep is None:
            self.kept_doubles.append(set(ids))
            self.revision += 1
        else:
            self.do_items_delete([one for one in ids if one != keep])

    def waiting_version(self, item_id, version):
        found = self.version_of(self.find(item_id), version)
        if not found["waiting"]:
            raise Problem("changed", "This was already decided.", "Maybe you said yes or no on another computer.")
        return found

    def do_waiting_approve(self, id, version, text=None):
        found = self.waiting_version(id, version)
        if text is not None and self.items[id]["kind"] == "tool":
            self.check_tool(text)
        found["waiting"] = False
        self.items[id]["current"] = found["version"]
        self.log.append((self.now(), id, found["version"]))
        if text is not None:
            self.put(id, person(), text=text)
        self.revision += 1

    def do_waiting_reject(self, id, version):
        found = self.waiting_version(id, version)
        found["waiting"], found["rejected"] = False, True
        self.revision += 1

    def do_waiting_choose(self, id, version=None, text=None):
        item = self.find(id)
        if not item["choice"]:
            raise Problem("changed", "This was already decided.")
        if (version is None) == (text is None):
            raise Problem("invalid", "Choose one version or write a text.")
        wanted = self.version_of(item, version)["text"] if version else text
        item["choice"] = []
        self.put(id, person(), text=wanted)

    @staticmethod
    def check_tool(text):
        """A connection to a tool is a small settings file. The program refuses one that it can't read."""
        try:
            json.loads(text)
        except ValueError:
            raise Problem("invalid", "This is not a tool connection that Mytopus understands.", 'It needs a "command" or a "url".') from None

    # ---- what happened ----

    def do_activity_list(self, before=None, limit=20):
        newest_first = sorted(reversed(self.log), key=lambda e: e[0], reverse=True)
        entries = [e for e in newest_first if before is None or e[0] < before]
        groups = []
        for at, item_id, version_id in entries:
            item = self.items[item_id]
            version = self.version_of(item, version_id)
            by = version["by"]
            if not groups or groups[-1]["by"] != by or groups[-1]["from"] - at >= PAUSE:
                # The next page starts before the last time here, so nothing is cut within one.
                if len(groups) >= limit and groups[-1]["from"] != at:
                    break
                groups.append({"key": version_id, "by": by, "from": at, "to": at, "changes": []})
            group = groups[-1]
            group["from"] = at
            # Taking back a new area would leave its things without one.
            is_new_area = item["kind"] == "area" and version["what"] == "created"
            group["changes"].append(
                {
                    "id": item_id,
                    "version": version_id,
                    "kind": item["kind"],
                    "area": version["area"],
                    "title": version["title"],
                    "what": version["what"],
                    "at": at,
                    "can_undo": item["current"] == version_id and not version["undone"] and not is_new_area,
                }
            )
        return {"groups": groups, "more": sum(len(g["changes"]) for g in groups) < len(entries)}

    def undo(self, item_id, version_id):
        item = self.find(item_id)
        version = self.version_of(item, version_id)
        if item["current"] != version_id or version["undone"]:
            raise Problem("changed", "This was changed again since then.", "Open it to see its history.")
        version["undone"] = True
        if version["before"]:
            old = self.version_of(item, version["before"])
            content = {name: old[name] for name in ("title", "text", "area", "tags", "files")}
            self.put(item_id, person(), what="deleted" if old["what"] == "deleted" else "changed", **content)
        else:
            self.put(item_id, person(), what="deleted")

    def do_activity_undo(self, id, version):
        self.undo(id, version)

    def do_activity_undo_chat(self, agent, session):
        undone, left = 0, []
        for _, item_id, version_id in list(self.log):
            version = self.version_of(self.items[item_id], version_id)
            by = version["by"]
            if by["agent"] != agent or by["session"] != session or version["undone"]:
                continue
            try:
                self.undo(item_id, version_id)
                undone += 1
            except Problem as problem:
                left.append({"id": item_id, "title": version["title"], "why": problem.body["message"]})
        return {"undone": undone, "left": left}

    # ---- areas ----

    def need_area(self, area_id):
        for area in self.areas:
            if area["id"] == area_id:
                return area
        raise Problem("not_found", "This area doesn't exist any more.")

    def do_areas_list(self):
        out = []
        for area in self.areas:
            counts = {}
            for item in self.items.values():
                now = self.shown(item)
                if item["kind"] != "area" and now["area"] == area["id"] and now["what"] != "deleted":
                    counts[item["kind"]] = counts.get(item["kind"], 0) + 1
            out.append({**area, "counts": counts})
        return {"areas": out}

    def check_folders(self, area_id, folders):
        """A folder needs its full path and can only belong to one area."""
        for path in folders:
            if not path.startswith("/") and path[1:3] != ":\\":
                raise Problem("invalid", f"“{path}” is not the full path of a folder.", "Choose the folder on the screen, or copy its full path.")
            for area in self.areas:
                if area["id"] != area_id and path in area["folders"]:
                    raise Problem("exists", f"The folder “{path}” already belongs to the area “{area['title']}”.", "Remove it there first.")

    def do_areas_save(self, title, id=None, project=False, **rest):
        if not title.strip():
            raise Problem("invalid", "The area needs a name.")
        self.check_folders(id, rest.get("folders", []))
        if id is None:
            area_id = ("projects/" if project else "") + "-".join(title.casefold().split())
            if any(a["id"] == area_id for a in self.areas):
                raise Problem("exists", "There is already an area with this name.", "Choose another name.")
            area = self.new_area(area_id, title)
            self.areas.append(area)
        else:
            area = self.need_area(id)
        area.update({"title": title, **rest})
        self.revision += 1
        return {"id": area["id"]}

    def do_areas_delete(self, id, move_to=None):
        area = self.need_area(id)
        if area["built_in"]:
            raise Problem("not_allowed", "This area always stays.")
        if move_to is not None:
            self.need_area(move_to)
        for item_id, item in list(self.items.items()):
            if item["kind"] != "area" and self.shown(item)["area"] == id:
                if move_to is None:
                    self.put(item_id, person(), what="deleted")
                else:
                    self.put(item_id, person(), area=move_to)
        self.areas.remove(area)
        self.revision += 1

    # ---- agents ----

    def need_agent(self, agent_id):
        for one in self.agents:
            if one["id"] == agent_id:
                return one
        raise Problem("not_found", "Mytopus doesn't know this agent.")

    def need_known(self, agent_id):
        """An agent whose files Mytopus can change."""
        one = self.need_agent(agent_id)
        if one["connected"] and one["options"] is None and one["folder"] is None:
            raise Problem("not_allowed", "Mytopus doesn't know the files of this agent.")
        return one

    def do_agents_list(self):
        agents = []
        for one in self.agents:
            shown = {k: v for k, v in one.items() if k not in ("changes", "left_out")}
            if one["connected"]:
                shown["notes"] = one["notes"] + one["left_out"]
            agents.append(shown)
        return {"agents": agents}

    def check_agent_folder(self, folder):
        """Mytopus reads everything in this folder, so it has to be one that belongs to the agent alone."""
        path = folder.rstrip("\\/").casefold()
        if not folder.startswith("/") and folder[1:3] != ":\\":
            raise Problem("invalid", "This is not the full path of a folder.", "Choose the folder on the screen, or copy its full path.")
        if len(path) < 3:
            raise Problem("invalid", "This is a whole drive.", "Choose the folder of the agent in it.")
        if "missing" in path:
            raise Problem("invalid", "This folder does not exist.", "Look for a mistake in the path.")
        if path == HOME.casefold():
            raise Problem("invalid", "This is your home folder, with everything that you have.", "Choose the folder of the agent in it.")
        if any(path.startswith(own.casefold()) for own in (self.brain_folder, self.data_folder)):
            raise Problem("invalid", "This folder belongs to Mytopus itself.", "Choose the folder of the agent.")
        for one in self.agents:
            own = one["changes"][0]["path"].casefold().rpartition("\\")[0] if one["changes"] else None
            if own and f"{path}\\".startswith(f"{own}\\"):
                raise Problem("invalid", f"This folder belongs to {one['name']}, which Mytopus knows already.", "Connect that agent instead.")

    def do_agents_other(self, name, folder):
        if not name.strip():
            raise Problem("invalid", "The agent needs a name.")
        if any(a["name"].casefold() == name.strip().casefold() for a in self.agents):
            raise Problem("exists", "This agent is already in the list.", "Look for it above.")
        if folder is not None:
            self.check_agent_folder(folder)
        agent_id = self.new_id("other")
        self.agents.append(self.new_other(agent_id, name.strip()) if folder is None else self.new_custom(agent_id, name.strip(), folder))
        self.revision += 1
        return self.do_agents_text(agent_id)

    def do_agents_text(self, id):
        one = next((a for a in self.agents if a["id"] == id), None)
        if one is None or (one["folder"] is None and not (one["connected"] and one["options"] is None)):
            raise Problem("not_found", "You did not add this agent.")
        return {"id": id, "text": '{\n  "mytopus": {\n    "command": "mytopus",\n    "args": ["serve", "--agent", "' + id + '"]\n  }\n}'}

    def do_agents_forget(self, id):
        one = self.need_agent(id)
        if one["folder"] is not None and one["connected"]:
            raise Problem("not_allowed", "This agent is still connected.", "Disconnect it first.")
        if one["folder"] is None and (one["options"] is not None or not one["connected"]):
            raise Problem("not_allowed", "This agent can only be disconnected.")
        self.agents.remove(one)
        self.revision += 1

    # ---- passwords of tool connections ----

    def do_secrets_list(self):
        return {"secrets": [{"name": s["name"], "tools": s["tools"], "saved": s["value"] is not None} for s in self.secrets]}

    def need_secret(self, name):
        for one in self.secrets:
            if one["name"] == name:
                return one
        raise Problem("not_found", "No connection needs this any more.")

    def do_secrets_set(self, name, value):
        if not value:
            raise Problem("invalid", "The password is empty.")
        one = self.need_secret(name)
        if one.get("is_shared"):
            hint = "Give each of them its own name first, so that only the right one gets this login."
            raise Problem("not_allowed", "Different tool connections have this name.", hint)
        one["value"] = value
        self.revision += 1

    def do_secrets_delete(self, name):
        self.need_secret(name)["value"] = None
        self.revision += 1

    def do_agents_preview(self, id, options=None, remove=False):
        one = self.need_known(id)
        options = {"unasked": False, **(options or EVERYTHING)}
        has = one["options"] if one["connected"] else NOTHING
        changes = []
        for change in one["changes"]:
            part = change["part"]
            if remove or (has[part] and not options[part]):
                lines = [{"t": {"+": "-"}.get(line["t"], line["t"]), "s": line["s"]} for line in change["lines"] if line["t"] != "-"]
                what = "removed" if change["what"] == "new" else "changed"
            elif options[part] and (not has[part] or one["outdated"]):
                lines, what = change["lines"], change["what"]
            else:
                continue
            same = next((other for other in changes if other["path"] == change["path"]), None)
            if same:  # two changes of one file are one change
                same["why"] += f" {change['why']}"
                same["diff"][0]["lines"] = same["diff"][0]["lines"] + lines
                continue
            changes.append({"path": change["path"], "why": change["why"], "what": what, "diff": [{"file": None, "lines": lines}]})
        return {"changes": changes, "notes": one["left_out"] if not remove else [], "stamp": self.stamp_for(id, remove)}

    def stamp_for(self, agent_id, remove):
        return hashlib.sha256(f"{agent_id} {remove} {self.stamp}".encode()).hexdigest()[:16]

    def check_stamp(self, agent_id, remove, stamp):
        if stamp != self.stamp_for(agent_id, remove):
            raise Problem("changed", "The files of this agent changed in the meantime.", "Look at the changes again.")

    def do_agents_connect(self, id, options, stamp):
        self.check_stamp(id, False, stamp)
        one = self.need_known(id)
        options = {**options, "unasked": options.get("unasked", False) and one["can_be_unasked"]}
        one.update({"connected": True, "options": options, "outdated": False, "problem": None})
        self.revision += 1
        return {"notes": one["left_out"] + self.connect_notes}

    @staticmethod
    def let_go(one):
        one.update({"connected": False, "options": None if one["folder"] is None else dict(NOTHING)})

    def do_agents_disconnect(self, id, stamp):
        self.check_stamp(id, True, stamp)
        self.let_go(self.need_known(id))
        self.revision += 1
        return {"notes": []}

    def do_agents_disconnect_all(self):
        """Agents with a file that can't be read or written stay as they are."""
        problems = []
        for one in self.agents:
            if one["connected"] and one["problem"]:
                problems.append({"agent": one["name"], "problem": one["problem"]})
            else:
                self.let_go(one)
        self.revision += 1
        return {"problems": problems}

    def do_agents_look(self, id):
        self.need_agent(id)
        return {"found": self.known.get(id, [])}

    def do_agents_bring_in(self, id, area, keys, left):
        one = self.need_agent(id)
        self.need_area(area)
        saved, waiting, skipped = 0, 0, []
        for found in self.known.get(id, []):
            found["left"] = found["left"] or found["key"] in left
            if found["key"] not in keys:
                continue
            if found["problem"] or found["known"]:
                skipped.append({"title": found["title"], "why": found["problem"] or "It was already here."})
                continue
            is_odd = bool(found["reasons"])
            place = found["area"] or area  # what belongs to a project stays there
            files = [{"path": path, "text": f"This is {path}."} for path in dict.fromkeys(found["files"])]
            self.add(found["kind"], place, found["title"], found["preview"], agent(id, one["name"], who="import"), files=files, waiting=is_odd, reasons=found["reasons"], source=found["source"])
            found.update(known=True, left=False)
            saved += 1
            waiting += is_odd
        one["reviewed"] = True
        self.revision += 1
        return {"saved": saved, "waiting": waiting, "skipped": skipped}

    # ---- tasks ----

    def do_tasks_list(self, area=None):
        tasks = []
        for item_id, item in self.items.items():
            now = self.shown(item)
            if item["kind"] != "task" or now["what"] == "deleted" or (area and now["area"] != area):
                continue
            fields = item["fields"]
            tasks.append(
                {
                    "id": item_id,
                    "area": now["area"],
                    "title": now["title"],
                    "text": now["text"],
                    "state": fields.get("state", "open"),
                    "agent_name": fields.get("claimed-by"),
                    "until": int(fields["claimed-until"]) if "claimed-until" in fields else None,
                    "branch": fields.get("branch"),
                    "files": fields["files"].split("\n") if fields.get("files") else [],
                    "at": now["at"],
                }
            )
        tasks.sort(key=lambda task: task["at"], reverse=True)
        return {"tasks": tasks, "warnings": self.warnings}

    def do_tasks_save(self, area, title, text, id=None):
        return self.do_items_save("task", area, title, text, id=id)

    def do_tasks_set(self, id, state):
        item = self.find(id)
        for name in ("claimed-by", "claimed-until"):
            item["fields"].pop(name, None)
        item["fields"]["state"] = state
        self.put(id, person())

    # ---- chats ----

    def chat_view(self, chat, hit=None):
        view = {name: value for name, value in chat.items() if name != "lines"}
        return {**view, "messages": len(chat["lines"]), "hit": hit}

    def do_chats_list(self, area=None, agent=None, query=None, offset=0, limit=50):
        found = []
        wanted = (query or "").casefold().strip()
        for chat in sorted(self.chats.values(), key=lambda c: c["ended"] or 0, reverse=True):
            if (area and chat["area"] != area) or (agent and chat["agent"] != agent):
                continue
            hit = None
            if wanted:
                for line in chat["lines"]:
                    at = line["text"].casefold().find(wanted)
                    if at >= 0:
                        hit = line["text"][max(0, at - 40) : at + len(wanted) + 60]
                        break
                if hit is None and wanted not in chat["title"].casefold():
                    continue
            found.append(self.chat_view(chat, hit))
        return {"chats": found[offset : offset + min(limit, 200)], "total": len(found)}

    def need_chat(self, chat_id):
        if chat_id not in self.chats:
            raise Problem("not_found", "This chat doesn't exist any more.")
        return self.chats[chat_id]

    def do_chats_get(self, id, offset=0, limit=50):
        chat = self.need_chat(id)
        return {"chat": self.chat_view(chat), "messages": chat["lines"][offset : offset + min(limit, 200)], "total": len(chat["lines"])}

    def do_chats_move(self, ids, area):
        self.need_area(area)
        for chat_id in ids:
            self.need_chat(chat_id)["area"] = area
        self.revision += 1

    def do_chats_erase(self, id):
        self.need_chat(id)
        del self.chats[id]
        self.revision += 1

    def do_chats_continue(self, id):
        chat = self.need_chat(id)
        asked = next((line["text"] for line in chat["lines"] if line["role"] == "person"), "")
        last = next((line["text"] for line in reversed(chat["lines"]) if line["role"] == "agent"), "")
        return {
            "text": f"Go on with the chat \"{chat['title']}\" that I had with {chat['agent_name']}.\n\n"
            f"What I asked:\n{asked}\n\nWhere it stopped:\n{last}"
        }

    def do_chats_bring_in(self):
        if all(area["chats"] == "nothing" for area in self.areas):
            raise Problem("invalid", "No area keeps chats at the moment.", "Choose in an area what should be saved of your chats, then try again.")
        for number in range(1, 4):
            self.add_chat("codex", "Codex", f"Older chat {number}", [("person", "Where did we stop?"), ("agent", "At the photos.")], started=self.ago(number * 30 * DAY))
        self.revision += 1
        return {"added": 3}

    # ---- computers and recovery ----

    def do_computers_list(self):
        return {"computers": self.computers}

    def do_computers_add_start(self):
        if self.place is None:
            raise Problem("no_copy", "There is no shared place for the copy yet.", "Your computers meet there.")
        self.add_until = self.now() + 30 * MINUTE
        self.add_left = list(self.add_answers)
        self.add_now = ("waiting", None)
        letters = "".join(self.dice.choice(CODE_LETTERS) for _ in range(25))
        code = "-".join(letters[i : i + 5] for i in range(0, 25, 5))
        return {"code": code, "qr": pretend_qr(code), "until": self.add_until}

    def do_computers_add_status(self):
        if self.add_now is None:
            raise NO_CODE
        self.add_now = next_of(self.add_left)
        return self.adding()

    def adding(self):
        """The name comes from the other computer, so nobody gets to know it before that computer is let in."""
        state, name = self.add_now
        return {"state": state, "name": name if state in ("done", "withdrawn") else None, "check": self.number if state == "asking" else None}

    def do_computers_add_answer(self, yes, check=None):
        """A no always counts, also right after a yes."""
        if self.add_now is None:
            raise NO_CODE
        state, name = self.add_now
        if yes:
            if state != "asking":
                raise NO_CODE
            if check != self.number:
                raise OTHER_NUMBER
            new = self.new_computer(self.new_id("computer"), name, added=self.now(), last_seen=self.now(), added_by=self.me())
            self.computers.append(new)
            state = "done"
        elif state == "done":
            self.shut_out(self.computers[-1])
            state = "withdrawn"
        elif state in ("waiting", "asking"):
            state = "refused"
        self.add_now = (state, name)
        self.add_left = [self.add_now]
        self.revision += 1
        return self.adding()

    def this(self):
        return next(one for one in self.computers if one["this"])

    def me(self):
        return self.computer["id"], self.computer["name"], self.now()

    def shut_out(self, computer):
        doer = dict(zip(("id", "name", "at"), self.me()))
        computer.update(removed=True, removed_by=doer, contested=False)

    def need_computer(self, computer_id):
        for computer in self.computers:
            if computer["id"] == computer_id:
                if computer["this"]:
                    raise Problem("not_allowed", "This is the computer you are using right now.", "Remove it from another one of your computers.")
                return computer
        raise Problem("not_found", "This computer is not in your brain.")

    def do_computers_look(self, id, since=None, back=()):
        self.need_computer(id)
        deeds = {"added": [], "removed": [], "kits": [], "changes": 0, "out": [], **self.deeds.get(id, {})}
        if not set(back) <= {one["id"] for one in deeds["removed"]}:
            raise Problem("not_found", "This doesn't exist any more.")
        if since is None and not back:
            deeds |= {"changes": 0, "out": []}
        # Two others can have shut out this computer. Then both have to go before it is in again.
        others = [doer for doer in self.removed_by if doer["id"] != id] if self.phase in SHUT_OUT else []
        again = [{"id": one["id"], "name": one["name"]} for one in deeds["removed"] if one["id"] in back and not (others and one["id"] == self.computer["id"])]
        return {**deeds, "back": again, "by": ("this" if self.phase == "ready" else "kit") if self.signs == "" else self.signs}

    def do_computers_remove(self, id, since=None, back=(), key=None):
        seen = self.do_computers_look(id, since, back)
        if key is not None and self.read_key(key) != self.key:
            raise Problem("wrong", "This recovery kit does not fit your brain.", "Check whether you have a newer one.")
        if seen["by"] is None or (seen["by"] == "kit" and key is None):
            raise Problem("not_allowed", "This needs your recovery kit.")
        if self.computer["id"] in back:
            self.removed_by = [doer for doer in self.removed_by if doer["id"] != id]
        for one in seen["back"]:
            (self.this() if one["id"] == self.computer["id"] else self.need_computer(one["id"])).update(removed=False, removed_by=None, contested=False)
            if one["id"] == self.computer["id"]:
                self.phase = "ready"
        for one in [{"id": id}, *seen["out"]]:
            self.shut_out(self.need_computer(one["id"]))
        if not any(one["contested"] for one in self.computers):
            self.notices = [notice for notice in self.notices if notice["id"] != "contested"]
        self.revision += 1
        return {"told": self.told}

    def kit(self, key):
        rest = key[len(KEY_START) :]
        groups = [KEY_START] + [rest[i : i + 6] for i in range(0, len(rest), 6)]
        return {
            "key": key,
            "groups": groups,
            "qr": pretend_qr(key),
            "ask": "Type the last 6 letters",
            "file_name": "Mytopus recovery kit.txt",
            "file_text": f"MYTOPUS RECOVERY KIT\r\n\r\nYour recovery key:\r\n\r\n    {key}\r\n\r\n"
            f"The same key in groups, to read it or type it:\r\n\r\n    {' '.join(groups)}\r\n\r\nKEEP IT SAFE\r\n",
        }

    def do_recovery_new(self):
        self.next_key = self.new_key()
        return {"kit": self.kit(self.next_key)}

    def do_recovery_confirm(self, typed):
        if self.next_key is None:
            raise Problem("not_ready", "There is no new kit.")
        if "".join(typed.split()).upper() != self.next_key[-6:]:
            raise Problem("wrong", "These aren't the last 6 letters.", "Look at the kit that you saved, not at the screen.")
        self.key, self.next_key = self.next_key, None
        self.kit_saved = True
        self.revision += 1
        return {"told": self.told}

    def do_recovery_test(self, key):
        if self.read_key(key) != self.key:
            if self.place and self.kit_problem:  # it could be too new for this computer
                raise Problem(**self.kit_problem)
            return {"works": False, "copy": "off", "problem": None}
        copy = "off" if self.place is None else "failed" if self.kit_problem else "works"
        return {"works": True, "copy": copy, "problem": self.kit_problem if copy == "failed" else None}

    # ---- where the copy is kept ----

    @staticmethod
    def address(place):
        return {"folder": "path", "webdav": "url", "s3": "bucket", "sftp": "host"}[place["type"]]

    def problem_with(self, place, secret):
        where = place[self.address(place)]
        if place["type"] == "webdav" and where.startswith("http://") and not place["http_ok"]:
            return Problem("not_allowed", "This address is not protected.", "Use an address that starts with https://.")
        if "offline" in where:
            return Problem("offline", "This place can't be reached right now.", "Check the internet connection, then try again.")
        if "missing" in where:
            return Problem("not_found", "This folder doesn't exist.", "Choose another folder.")
        if place["type"] in ("webdav", "s3") and secret == "wrong":
            return Problem("refused", "The server didn't accept the password.", "Type it again.")
        return None

    def do_copy_get(self):
        return {"place": self.place, "suggestions": self.suggestions}

    def brain_in(self, place):
        """None, "same" or "other". Before the set-up, every brain is another one."""
        brain = self.brains.get(place[self.address(place)])
        return "other" if brain and self.phase != "ready" else brain

    def keys_to_confirm(self, place):
        """What an SSH server shows, as long as the person did not say that it is theirs. Empty for all other places."""
        if place["type"] != "sftp":
            return []
        host = place["host"]
        keys = self.servers.setdefault(host, [pretend_server_key(kind, host) for kind in ("ED25519", "ECDSA", "RSA")])
        return [] if self.trusted.get(host) in [key["fingerprint"] for key in keys] else keys

    def do_copy_check(self, place, secret=None, trust=None):
        keys = self.keys_to_confirm(place)
        if trust in [key["fingerprint"] for key in keys]:
            self.trusted[place["host"]] = trust
            keys = []
        if keys:
            problem = OTHER_SERVER if place["host"] in self.trusted else None
            brain = None
        else:
            problem = self.problem_with(place, secret)
            brain = None if problem else self.brain_in(place)
        if brain == "other" and self.phase == "ready":
            problem = OTHER_BRAIN
        return {
            "ok": problem is None and not keys,
            "has_brain": brain is not None,
            "same_brain": brain == "same",
            "server_keys": keys,
            "problem": problem.body if problem else None,
        }

    def need_server(self, place):
        """The screens have to ask the person before they use a server."""
        if self.keys_to_confirm(place):
            self.complaints.append(f"{place['host']} was used, but nobody said that this server is the right one")

    def need_brain(self, place, secret):
        self.need_server(place)
        problem = self.problem_with(place, secret)
        if problem:
            raise problem
        if place[self.address(place)] not in self.brains:
            raise Problem("not_found", "There is no brain in this place.", "Choose the place that your other computer uses.")

    def use_place(self, place):
        self.place = place
        labels = [s["label"] for s in self.suggestions if s["place"] == place]
        self.place_label = labels[0] if labels else place[self.address(place)]
        self.copied = self.now()

    def do_copy_set(self, place, secret=None):
        if place is None:
            self.place = self.place_label = self.copy_problem = None
        else:
            self.need_server(place)
            problem = self.problem_with(place, secret)
            if problem:
                raise problem
            if self.brain_in(place) == "other":
                raise OTHER_BRAIN
            self.use_place(place)
            self.copy_problem = None
        self.revision += 1

    def do_copy_now(self):
        self.copy_busy_until = self.now() + 1200
        self.copied = self.copy_busy_until
        self.copy_problem = None
        if self.phase in SHUT_OUT and self.after_a_look:
            self.phase = self.after_a_look.pop(0)
            self.revision += 1

    # ---- settings ----

    def do_settings_get(self):
        return {**self.settings, "sync": dict(self.settings["sync"]), "brain_folder": self.brain_folder, "data_folder": self.data_folder}

    def do_settings_set(self, sync=None, **changes):
        self.settings.update(changes)
        self.settings["sync"].update(sync or {})

    def do_export(self, path):
        if not path.startswith("/") and path[1:3] != ":\\":
            raise Problem("invalid", "This is not the full path of a folder.")
        if "missing" in path:
            raise Problem("not_found", "This folder does not exist.")
        return {"files": len(self.items)}

    def do_open(self, what):
        return None
