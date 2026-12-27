"""The contract of docs/app-api.md as shapes that a program can check.

The pretend program checks every request of the screens and every answer of its own against these shapes. So neither the
screens nor the tests can quietly use something that the real program does not have.
"""

TEXT = "text"
YES_NO = "yes or no"
NUMBER = "number"


class Maybe:
    """May be null."""

    def __init__(self, shape):
        self.shape = shape


class Optional:
    """May be left out. Only for requests."""

    def __init__(self, shape):
        self.shape = shape


class OneOf:
    """One of these exact texts."""

    def __init__(self, *values):
        self.values = values


class Either:
    """One of several objects, told apart by their field `type`."""

    def __init__(self, **shapes):
        self.shapes = shapes


class MapOf:
    """An object with any names and values of one shape."""

    def __init__(self, shape):
        self.shape = shape


ITEM_KINDS = ("fact", "instruction", "skill", "tool", "agent-file", "task", "handoff")
KIND = OneOf(*ITEM_KINDS)
# The settings of an area can wait for an OK too, and they are in the list of what happened.
KIND_OR_AREA = OneOf(*ITEM_KINDS, "area")
BY = {
    "who": OneOf("person", "agent", "import", "folder"),
    "agent": Maybe(TEXT),
    "agent_name": Maybe(TEXT),
    "session": Maybe(TEXT),
    "computer": TEXT,
}
DIFF = [{"file": Maybe(TEXT), "lines": [{"t": OneOf(" ", "+", "-", "…"), "s": TEXT}]}]
ITEM = {
    "id": TEXT,
    "kind": KIND,
    "area": TEXT,
    "title": TEXT,
    "preview": TEXT,
    "tags": [TEXT],
    "at": NUMBER,
    "by": BY,
    "waiting": YES_NO,
    "conflict": YES_NO,
    "deleted": YES_NO,
}
PLACE = Either(
    folder={"type": TEXT, "path": TEXT},
    webdav={"type": TEXT, "url": TEXT, "user": TEXT, "http_ok": YES_NO},
    s3={"type": TEXT, "endpoint": TEXT, "region": TEXT, "bucket": TEXT, "prefix": TEXT, "key_id": TEXT},
    sftp={"type": TEXT, "host": TEXT, "port": NUMBER, "user": TEXT, "path": TEXT},
)
KIT = {"key": TEXT, "groups": [TEXT], "qr": TEXT, "ask": TEXT, "file_name": TEXT, "file_text": TEXT}
OPTIONS = {"text": YES_NO, "skills": YES_NO, "tools": YES_NO, "extras": YES_NO, "start_note": YES_NO, "unasked": YES_NO}
# Whoever says nothing about the permission does not give it.
CHOICES = {**OPTIONS, "unasked": Optional(YES_NO)}
PROBLEM = {"code": TEXT, "message": TEXT, "hint": Maybe(TEXT)}
SUGGESTION = {"label": TEXT, "place": PLACE, "has_brain": YES_NO}
CHAT = {
    "id": TEXT,
    "agent": TEXT,
    "agent_name": TEXT,
    "title": TEXT,
    "area": TEXT,
    "folder": Maybe(TEXT),
    "started": Maybe(NUMBER),
    "ended": Maybe(NUMBER),
    "messages": NUMBER,
    "only_summary": YES_NO,
    "computer": TEXT,
    "hit": Maybe(TEXT),
}
CHATS_KEPT = OneOf("nothing", "summaries", "full")
THEME = OneOf("system", "light", "dark")
# What comes in from the agents: by itself, after an OK, or not at all.
WAY = OneOf("auto", "ask", "off")
INCOMING_KINDS = ("facts", "rules", "skills", "added_skills", "commands", "tools", "extras", "projects")
# Where an agent has something from, if it is not just the person's or the agent's own. `name` is the plugin or the folder.
SOURCE = Maybe({"kind": OneOf("account", "plugin", "command", "project"), "name": Maybe(TEXT)})

ADDING = {
    "state": OneOf("waiting", "asking", "done", "refused", "withdrawn", "expired"),
    "name": Maybe(TEXT),
    "check": Maybe(TEXT),
}

# A computer, or a recovery kit, which has no name.
DOER = {"id": TEXT, "name": Maybe(TEXT), "at": NUMBER}

STATE = {
    "version": TEXT,
    "os": OneOf("windows", "mac", "linux"),
    "phase": OneOf("new", "ready", "removed", "contested", "locked", "damaged", "newer"),
    "revision": NUMBER,
    "computer": Maybe({"id": TEXT, "name": TEXT}),
    "again": YES_NO,
    "removed_by": [DOER],
    "waiting": NUMBER,
    "kit_saved": YES_NO,
    "copy": {
        "on": YES_NO,
        "label": Maybe(TEXT),
        "last": Maybe(NUMBER),
        "busy": YES_NO,
        "problem": Maybe(PROBLEM),
    },
    "notices": [
        {
            "id": TEXT,
            "level": OneOf("info", "warn", "problem"),
            "message": TEXT,
            "hint": Maybe(TEXT),
            "can_close": YES_NO,
        }
    ],
}

VERSION = {
    "version": TEXT,
    "at": NUMBER,
    "by": BY,
    "what": OneOf("created", "changed", "deleted"),
    "current": YES_NO,
    "waiting": YES_NO,
    "rejected": YES_NO,
}
WAITING = {
    "id": TEXT,
    "version": TEXT,
    "kind": KIND_OR_AREA,
    "area": TEXT,
    "title": TEXT,
    "by": BY,
    "at": NUMBER,
    "is_new": YES_NO,
    "reasons": [TEXT],
    "source": SOURCE,
    "text": TEXT,
    "diff": DIFF,
}
CHOICE = {
    "id": TEXT,
    "kind": KIND_OR_AREA,
    "area": TEXT,
    "title": TEXT,
    "versions": [{"version": TEXT, "by": BY, "at": NUMBER, "text": TEXT, "diff": DIFF}],
}
DOUBLE = {
    "id": TEXT,
    "kind": KIND,
    "area": TEXT,
    "title": TEXT,
    "text": TEXT,
    "items": [{"id": TEXT, "title": TEXT, "by": BY, "at": NUMBER}],
}
GROUP = {
    "key": TEXT,
    "by": BY,
    "from": NUMBER,
    "to": NUMBER,
    "changes": [
        {
            "id": TEXT,
            "version": TEXT,
            "kind": KIND_OR_AREA,
            "area": TEXT,
            "title": TEXT,
            "what": OneOf("created", "changed", "deleted"),
            "at": NUMBER,
            "can_undo": YES_NO,
        }
    ],
}
AREA = {
    "id": TEXT,
    "title": TEXT,
    "all_agents": YES_NO,
    "agents": [TEXT],
    "chats": CHATS_KEPT,
    "folders": [TEXT],
    "counts": MapOf(NUMBER),
    "built_in": YES_NO,
}
AGENT = {
    "id": TEXT,
    "name": TEXT,
    "installed": YES_NO,
    "connected": YES_NO,
    "reviewed": YES_NO,
    "folder": Maybe(TEXT),
    "options": Maybe(OPTIONS),
    "can_be_unasked": YES_NO,
    "last_used": Maybe(NUMBER),
    "outdated": YES_NO,
    "notes": [TEXT],
    "problem": Maybe(PROBLEM),
}
TASK = {
    "id": TEXT,
    "area": TEXT,
    "title": TEXT,
    "text": TEXT,
    "state": OneOf("open", "claimed", "done", "cancelled"),
    "agent_name": Maybe(TEXT),
    "until": Maybe(NUMBER),
    "branch": Maybe(TEXT),
    "files": [TEXT],
    "at": NUMBER,
}
COMPUTER = {
    "id": TEXT,
    "name": TEXT,
    "this": YES_NO,
    "added": NUMBER,
    "added_by": Maybe(DOER),
    "last_seen": Maybe(NUMBER),
    "removed": YES_NO,
    "removed_by": Maybe(DOER),
    "contested": YES_NO,
}
NAMED = {"id": TEXT, "name": TEXT}
TOUCHED = {"id": TEXT, "name": TEXT, "at": NUMBER}

# method: (request, answer)
METHODS = {
    "state": ({}, STATE),
    "notices.close": ({"id": TEXT}, {}),
    "setup.look": (
        {},
        {
            "computer_name": TEXT,
            "brain_folder": TEXT,
            "keychain": OneOf("system", "file"),
            "agents": [{"id": TEXT, "name": TEXT, "installed": YES_NO, "can_be_unasked": YES_NO, "options": Maybe(OPTIONS)}],
            "places": [SUGGESTION],
        },
    ),
    "setup.create": (
        {"computer_name": TEXT, "put_aside": Optional(YES_NO), "take_over": Optional(YES_NO), "without": Optional(MapOf(NUMBER))},
        {"kit": KIT},
    ),
    "setup.recover_open": (
        {"key": TEXT, "place": PLACE, "secret": Optional(TEXT), "put_aside": Optional(YES_NO)},
        {"computers": [COMPUTER], "removed": [COMPUTER], "missing": [TEXT], "incomplete": YES_NO},
    ),
    "setup.recover_look": ({"remove": [TEXT], "back": Optional([TEXT])}, {"changes": Maybe(NUMBER)}),
    "setup.recover": ({"computer_name": TEXT, "remove": [TEXT], "back": Optional([TEXT])}, {}),
    "setup.join_start": (
        {"code": TEXT, "place": PLACE, "secret": Optional(TEXT), "computer_name": TEXT, "put_aside": Optional(YES_NO)},
        {},
    ),
    "setup.join_status": ({}, {"state": OneOf("waiting", "asking", "ready", "refused", "expired"), "check": Maybe(TEXT)}),
    "setup.join_answer": ({"yes": YES_NO, "check": Optional(TEXT)}, {}),
    "items.list": (
        {
            "area": Optional(TEXT),
            "kind": Optional(KIND),
            "query": Optional(TEXT),
            "deleted": Optional(YES_NO),
            "offset": Optional(NUMBER),
            "limit": Optional(NUMBER),
        },
        {"items": [ITEM], "total": NUMBER},
    ),
    "items.get": (
        {"id": TEXT},
        {
            "item": ITEM,
            "text": TEXT,
            "files": [{"path": TEXT, "size": NUMBER, "text": Maybe(TEXT)}],
            "fields": MapOf(TEXT),
            "heads": [TEXT],
            "versions": [VERSION],
        },
    ),
    "items.version": ({"id": TEXT, "version": TEXT}, {"title": TEXT, "text": TEXT, "diff": DIFF}),
    "items.save": (
        {
            "id": Optional(TEXT),
            "kind": KIND,
            "area": TEXT,
            "title": TEXT,
            "text": TEXT,
            "tags": Optional([TEXT]),
            "files": Optional([{"path": TEXT, "text": TEXT}]),
            "heads": Optional([TEXT]),
            "even_if_secret": Optional(YES_NO),
        },
        {"id": TEXT},
    ),
    "items.delete": ({"ids": [TEXT]}, {}),
    "items.restore": ({"ids": [TEXT]}, {}),
    "items.move": ({"ids": [TEXT], "area": TEXT}, {}),
    "items.erase": ({"id": TEXT}, {"still_seen": [{"agent_name": TEXT, "path": TEXT}]}),
    "waiting.list": ({}, {"items": [WAITING], "choices": [CHOICE], "doubles": [DOUBLE]}),
    "waiting.approve": ({"id": TEXT, "version": TEXT, "text": Optional(TEXT)}, {}),
    "waiting.reject": ({"id": TEXT, "version": TEXT}, {}),
    "waiting.choose": ({"id": TEXT, "version": Optional(TEXT), "text": Optional(TEXT)}, {}),
    "waiting.keep": ({"ids": [TEXT], "keep": Optional(TEXT)}, {}),
    "activity.list": ({"before": Optional(NUMBER), "limit": Optional(NUMBER)}, {"groups": [GROUP], "more": YES_NO}),
    "activity.undo": ({"id": TEXT, "version": TEXT}, {}),
    "activity.undo_chat": (
        {"agent": TEXT, "session": TEXT},
        {"undone": NUMBER, "left": [{"id": TEXT, "title": TEXT, "why": TEXT}]},
    ),
    "areas.list": ({}, {"areas": [AREA]}),
    "areas.save": (
        {
            "id": Optional(TEXT),
            "title": TEXT,
            "project": Optional(YES_NO),
            "all_agents": Optional(YES_NO),
            "agents": Optional([TEXT]),
            "chats": Optional(CHATS_KEPT),
            "folders": Optional([TEXT]),
        },
        {"id": TEXT},
    ),
    "areas.delete": ({"id": TEXT, "move_to": Optional(TEXT)}, {}),
    "agents.list": ({}, {"agents": [AGENT]}),
    "agents.preview": (
        {"id": TEXT, "options": Optional(CHOICES), "remove": Optional(YES_NO)},
        {
            "changes": [{"path": TEXT, "why": TEXT, "what": OneOf("new", "changed", "removed"), "diff": DIFF}],
            "notes": [TEXT],
            "stamp": TEXT,
        },
    ),
    "agents.connect": ({"id": TEXT, "options": CHOICES, "stamp": TEXT}, {"notes": [TEXT]}),
    "agents.disconnect": ({"id": TEXT, "stamp": TEXT}, {"notes": [TEXT]}),
    "agents.disconnect_all": ({}, {"problems": [{"agent": TEXT, "problem": PROBLEM}]}),
    "agents.look": (
        {"id": TEXT},
        {
            "found": [
                {
                    "key": TEXT,
                    "kind": KIND,
                    "title": TEXT,
                    "preview": TEXT,
                    "path": TEXT,
                    "known": YES_NO,
                    "problem": Maybe(TEXT),
                    "reasons": [TEXT],
                    "files": [TEXT],
                    "source": SOURCE,
                    "area": Maybe(TEXT),
                    "left": YES_NO,
                }
            ]
        },
    ),
    "agents.bring_in": (
        {"id": TEXT, "area": TEXT, "keys": [TEXT], "left": [TEXT]},
        {"saved": NUMBER, "waiting": NUMBER, "skipped": [{"title": TEXT, "why": TEXT}]},
    ),
    "agents.other": ({"name": TEXT, "folder": Maybe(TEXT)}, {"id": TEXT, "text": TEXT}),
    "agents.text": ({"id": TEXT}, {"id": TEXT, "text": TEXT}),
    "agents.forget": ({"id": TEXT}, {}),
    "secrets.list": ({}, {"secrets": [{"name": TEXT, "tools": [TEXT], "saved": YES_NO}]}),
    "secrets.set": ({"name": TEXT, "value": TEXT}, {}),
    "secrets.delete": ({"name": TEXT}, {}),
    "tasks.list": ({"area": Optional(TEXT)}, {"tasks": [TASK], "warnings": [TEXT]}),
    "tasks.save": ({"id": Optional(TEXT), "area": TEXT, "title": TEXT, "text": TEXT}, {"id": TEXT}),
    "tasks.set": ({"id": TEXT, "state": OneOf("open", "done", "cancelled")}, {}),
    "chats.list": (
        {
            "area": Optional(TEXT),
            "agent": Optional(TEXT),
            "query": Optional(TEXT),
            "offset": Optional(NUMBER),
            "limit": Optional(NUMBER),
        },
        {"chats": [CHAT], "total": NUMBER},
    ),
    "chats.get": (
        {"id": TEXT, "offset": Optional(NUMBER), "limit": Optional(NUMBER)},
        {
            "chat": CHAT,
            "messages": [
                {"role": OneOf("person", "agent", "tool"), "text": TEXT, "at": Maybe(NUMBER), "tool": Maybe(TEXT)}
            ],
            "total": NUMBER,
        },
    ),
    "chats.move": ({"ids": [TEXT], "area": TEXT}, {}),
    "chats.erase": ({"id": TEXT}, {}),
    "chats.continue": ({"id": TEXT}, {"text": TEXT}),
    "chats.bring_in": ({}, {"added": NUMBER}),
    "computers.list": ({}, {"computers": [COMPUTER]}),
    "computers.add_start": ({}, {"code": TEXT, "qr": TEXT, "until": NUMBER}),
    "computers.add_status": ({}, ADDING),
    "computers.add_answer": ({"yes": YES_NO, "check": Optional(TEXT)}, ADDING),
    "computers.look": (
        {"id": TEXT, "since": Optional(NUMBER), "back": Optional([TEXT])},
        {
            "added": [TOUCHED],
            "removed": [TOUCHED],
            "kits": [NUMBER],
            "changes": NUMBER,
            "out": [NAMED],
            "back": [NAMED],
            "by": Maybe(OneOf("this", "kit")),
        },
    ),
    "computers.remove": (
        {"id": TEXT, "since": Optional(NUMBER), "back": Optional([TEXT]), "key": Optional(TEXT)},
        {"told": YES_NO},
    ),
    "recovery.new": ({}, {"kit": KIT}),
    "recovery.confirm": ({"typed": TEXT}, {"told": YES_NO}),
    "recovery.test": ({"key": TEXT}, {"works": YES_NO, "copy": OneOf("off", "works", "failed"), "problem": Maybe(PROBLEM)}),
    "copy.get": ({}, {"place": Maybe(PLACE), "suggestions": [SUGGESTION]}),
    "copy.check": (
        {"place": PLACE, "secret": Optional(TEXT), "trust": Optional(TEXT)},
        {
            "ok": YES_NO,
            "has_brain": YES_NO,
            "same_brain": YES_NO,
            "server_keys": [{"kind": TEXT, "fingerprint": TEXT}],
            "problem": Maybe(PROBLEM),
        },
    ),
    "copy.set": ({"place": Maybe(PLACE), "secret": Optional(TEXT)}, {}),
    "copy.now": ({}, {}),
    "settings.get": (
        {},
        {
            "theme": THEME,
            "language": TEXT,
            "approve_on_each_computer": YES_NO,
            "sync": {kind: WAY for kind in INCOMING_KINDS},
            "brain_folder": TEXT,
            "data_folder": TEXT,
        },
    ),
    "settings.set": (
        {
            "theme": Optional(THEME),
            "language": Optional(TEXT),
            "approve_on_each_computer": Optional(YES_NO),
            "sync": Optional({kind: Optional(WAY) for kind in INCOMING_KINDS}),
        },
        {},
    ),
    "export": ({"path": TEXT}, {"files": NUMBER}),
    "open": ({"what": OneOf("brain_folder", "data_folder")}, {}),
}

ERROR_CODES = {
    "invalid",
    "not_ready",
    "not_found",
    "changed",
    "exists",
    "secret",
    "too_large",
    "wrong",
    "busy",
    "offline",
    "refused",
    "full",
    "other_brain",
    "agent_file",
    "not_allowed",
    "newer",
    "no_copy",
    "internal",
}


def differences(shape, value, where="it"):
    """Everything in `value` that is not as `shape` says, in plain sentences."""
    if isinstance(shape, Maybe):
        return [] if value is None else differences(shape.shape, value, where)
    if isinstance(shape, OneOf):
        return [] if value in shape.values else [f"{where} is {value!r}, not one of {shape.values}"]
    if isinstance(shape, Either):
        kind = value.get("type") if isinstance(value, dict) else None
        if kind not in shape.shapes:
            return [f"{where} has the unknown type {kind!r}"]
        return differences(shape.shapes[kind], value, where)
    if isinstance(shape, MapOf):
        if not isinstance(value, dict):
            return [f"{where} is not an object"]
        return [d for name, part in value.items() for d in differences(shape.shape, part, f"{where}.{name}")]
    if isinstance(shape, list):
        if not isinstance(value, list):
            return [f"{where} is not a list"]
        return [d for i, part in enumerate(value) for d in differences(shape[0], part, f"{where}[{i}]")]
    if isinstance(shape, dict):
        if not isinstance(value, dict):
            return [f"{where} is not an object"]
        out = [f"{where}.{name} is not in the contract" for name in value if name not in shape]
        for name, part in shape.items():
            may_miss = isinstance(part, Optional)
            if name in value:
                out += differences(part.shape if may_miss else part, value[name], f"{where}.{name}")
            elif not may_miss:
                out.append(f"{where}.{name} is missing")
        return out
    fits = {
        TEXT: lambda v: isinstance(v, str),
        YES_NO: lambda v: isinstance(v, bool),
        NUMBER: lambda v: isinstance(v, int) and not isinstance(v, bool),
    }[shape]
    return [] if fits(value) else [f"{where} is {type(value).__name__}, not {shape}"]


def check_request(method, params):
    if method not in METHODS:
        return [f"{method} is not in the contract"]
    return differences(METHODS[method][0], params, method)


def check_answer(method, answer):
    return differences(METHODS[method][1], answer, method)
