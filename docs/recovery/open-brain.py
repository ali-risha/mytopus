#!/usr/bin/env python3
"""Opens the encrypted copy of a Mytopus brain without Mytopus.

    python open-brain.py COPY KIT RESULT

    COPY    the folder "Mytopus encrypted copy" from your cloud drive or server
    KIT     a text file with your recovery key, or - to type the key
    RESULT  a new folder, in which everything is written as normal files

The files in RESULT are not encrypted any more. Keep them safe.

You need Python 3.9 or newer and the free program "age", version 1.3.0 or newer, from
https://github.com/FiloSottile/age. The copy is only read, never changed. Nothing is sent anywhere.

How the copy is built, and how to open it without this script, is in recovery-by-hand.md.

One thing is not checked here: the signatures of the changes. Mytopus ignores what somebody else
puts into the copy with an old key, for example from a computer that was stolen. This script can't
tell the difference.
"""

import argparse
import base64
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import unicodedata
import zlib
from collections import defaultdict
from datetime import datetime
from itertools import count
from pathlib import Path
from types import SimpleNamespace

KEY_START = "AGE-SECRET-KEY-PQ-1"
# The folder for each kind of entry, as in the brain folder.
FOLDERS = {
    "fact": "facts",
    "instruction": "instructions",
    "skill": "skills",
    "tool": "tools",
    "agent-file": "agent-files",
    "task": "tasks",
    "handoff": "handoffs",
}
# These count at once. All others wait for the OK of the person.
WITHOUT_OK = ("fact", "task", "handoff")
# No file of the copy has more than this in it.
MAX_UNPACKED = 64 * 1024 * 1024
# Nobody sees these two characters, but some emoji and Persian words need them.
JOINERS = "\u200c\u200d"
# What a damaged or made-up record can lead to.
BAD = (ValueError, KeyError, TypeError, AttributeError, OverflowError, RecursionError)

READ_ME = """\
Your brain, opened without Mytopus on {day}

The files in this folder are not encrypted. Keep them safe, and delete them when you don't need
them any more.

now        everything as it was in the end
waiting    what was new or changed, and still waited for your OK
deleted    deleted entries with their last content
older      earlier versions, and what you had refused
chats      saved chats
list.txt   every version with its day, its author and its computer

When two computers had changed the same entry at the same time, "now" has both versions. The older
one has "other" in its name. Mytopus shows them as one text if they fit together.

{problems}
"""

# What the person should know in the end. Each problem is in here once, the first one first.
problems = {}


def one_line(text):
    """A text without line breaks and other signs that could confuse a terminal or a list."""
    return " ".join(re.sub(r"[\x00-\x1f\x7f-\x9f]", " ", str(text)).split())


def report(problem):
    problems[one_line(problem)] = True


def digest(purpose, text):
    """The id of a record: a hash of the text and of what the text is for."""
    return hashlib.sha256(f"{purpose}\0{text}".encode()).hexdigest()


def computer_id(key):
    return digest("mytopus/device-id/v1", f"{key['sign']}\n{key['age']}")[:32]


def moment(ms, form="%Y-%m-%d %H:%M"):
    try:
        return datetime.fromtimestamp(ms / 1000).strftime(form)
    except (OverflowError, OSError, ValueError, TypeError):
        return "unknown day"


# --- Opening the files ---


def read_kit(text):
    """The recovery key in a text, also in groups or with letters that only look alike."""
    text = "".join(text.split()).upper()
    letters = re.sub("[^A-Z0-9]", "", text.partition(KEY_START)[2] or text)
    return KEY_START + letters[:58].translate(str.maketrans("OI1B", "0LL8"))


def find_age(name):
    program = shutil.which(name)
    if program is None:
        sys.exit("The program age was not found. Install it, or say where it is with --age.")
    run = subprocess.run([program, "--version"], capture_output=True, text=True, errors="replace")
    version = re.search(r"(\d+)\.(\d+)", run.stdout)
    if version and (int(version[1]), int(version[2])) < (1, 3):
        sys.exit(f"This is age {version[0]}, but version 1.3.0 or newer is needed.")
    return program


class Copy:
    """The folder with the encrypted copy, and the keys that open its files."""

    def __init__(self, folder, kit, age):
        self.folder, self.age, self.keys = folder, age, []
        complaint = "there are no files in the folder keys"
        for path in self.files("keys"):
            data, error = self.decrypt(path, [kit])
            if data is None:
                complaint = error
            else:
                self.keys += data.decode().split()
        if not self.keys:
            sys.exit(f"This recovery key does not open this copy ({complaint}).")

    def files(self, folder):
        return sorted((self.folder / folder).glob("*.age"))

    def decrypt(self, path, keys):
        """Open a file with whichever key fits. The keys go through a pipe, not into a file."""
        command = [self.age, "--decrypt", "-i", "-", str(path)]
        run = subprocess.run(command, input="\n".join(keys).encode(), capture_output=True)
        if run.returncode:
            return None, one_line(run.stderr.decode(errors="replace"))
        return run.stdout, None

    def records(self, path, packed=True):
        """The records in a file, one per line. Most files are gzip, followed by zeros that hide
        their exact size."""
        text, error = self.decrypt(path, self.keys)
        if text is None:
            report(f"{path.name} can't be opened ({error}).")
            return []
        try:
            if packed:
                unzip = zlib.decompressobj(31)
                text = unzip.decompress(text, MAX_UNPACKED)
                if not unzip.eof:
                    raise ValueError("not complete, or far too large")
            return [json.loads(line) for line in text.split(b"\n") if line]
        except (zlib.error, *BAD):
            report(f"{path.name} is damaged.")
            return []


def read_first(copy):
    """The first record: the id of the brain, and the name of its first computer."""
    try:
        text = copy.records(copy.folder / "brain.age", packed=False)[0]["genesis"]
        first = json.loads(text)
        names = {computer_id(first["device"]): one_line(first["name"])}
        return digest("mytopus/genesis/v1", text), names
    except (IndexError, *BAD):
        return None, {}


def read_change(text):
    change = json.loads(text)
    return SimpleNamespace(
        id=digest("mytopus/op-id/v1", text),
        dev=str(change["dev"]),
        seq=int(change["seq"]),
        at=int(change["at"]),
        seen={str(dev): int(seq) for dev, seq in change.get("seen", {}).items()},
        do=dict(change["do"]),
        what=str(change["do"]["t"]),
    )


def read_content(record):
    text = record.get("text")
    data = base64.b64decode(record["base64"]) if text is None else text.encode()
    if hashlib.sha256(bytes.fromhex(record["salt"]) + data).hexdigest() != record["blob"]:
        raise ValueError("this is not the content that belongs here")
    return data


def read_packs(copy, brain):
    """All changes and all contents, by their ids. The same one can be in several packs."""
    changes, contents = {}, {}
    for path in copy.files("packs"):
        for record in copy.records(path):
            try:
                if "op" in record:
                    change = read_change(record["op"])
                    changes[change.id] = change
                elif "blob" in record:
                    contents[record["blob"]] = read_content(record)
                elif brain and record.get("vault", brain) != brain:
                    report(f"{path.name} belongs to another brain.")
                    break
            except BAD:
                report(f"A record in {path.name} is damaged.")
    return changes, contents


# --- Working out what the brain looks like ---


def read_computers(changes, names):
    """Add the names of all other computers. Returns the last change that counts of each one that
    was removed."""
    last = {}
    for change in changes.values():
        try:
            if change.what == "device-add":
                names.setdefault(computer_id(change.do["key"]), one_line(change.do["name"]))
            elif change.what == "device-remove":
                device, number = change.do["device"], int(change.do["last"])
                last[device] = min(number, last.get(device, number))
        except BAD:
            report(f"The change {change.id[:8]} is damaged.")
    return last


def find_gaps(changes, names, last):
    """The changes of each computer have the numbers 1, 2, 3 and so on. Each change also says which
    numbers of the other computers its author knew. So missing ones are noticed."""
    numbers, highest = defaultdict(set), defaultdict(int)
    for change in changes.values():
        numbers[change.dev].add(change.seq)
        for dev, seq in {**change.seen, change.dev: change.seq}.items():
            highest[dev] = max(highest[dev], min(seq, last.get(dev, seq)))
    for dev, top in highest.items():
        missing = top - sum(1 for number in numbers[dev] if number <= top)
        if missing > 0:
            report(f"Changes from {names.get(dev, 'an unknown computer')} are missing: {missing}")


def read_versions(changes, contents, names, last):
    """All versions of all entries, by entry, and the ids of the chats that were erased."""
    entries, decisions, erased, erased_chats = defaultdict(list), {}, set(), set()
    for change in changes.values():
        do, what = change.do, change.what
        counts = change.dev in names and change.seq <= last.get(change.dev, change.seq)
        try:
            if what in ("put", "delete"):
                needs_ok = do["kind"] not in WITHOUT_OK or do.get("hold", False)
                version = SimpleNamespace(
                    id=change.id,
                    at=change.at,
                    dev=change.dev,
                    kind=str(do["kind"]),
                    parents=[str(parent) for parent in do.get("parents", [])],
                    digest=str(do["body"]) if what == "put" else None,
                    by=do.get("by"),
                    waits=what == "put" and needs_ok and not do.get("ok", False),
                    counts=counts,
                    place="older",
                    mark=moment(change.at, " %Y-%m-%d-%H%M%S"),
                    note="",
                )
                entries[str(do["item"])].append(version)
            elif counts and what == "forget":
                erased.add(do["item"])
            elif counts and what == "forget-chat":
                erased_chats.add(do["chat"])
            elif counts and what in ("approve", "reject"):
                decision = (change.at, change.id, what == "approve")
                decisions[do["op"]] = max(decision, decisions.get(do["op"], decision))
        except BAD:
            report(f"The change {change.id[:8]} is damaged.")
    # Erased entries are left out, even if their content is still somewhere in the copy.
    entries = {item: versions for item, versions in entries.items() if item not in erased}
    for versions in entries.values():
        for version in versions:
            decision = decisions.get(version.id, (0, "", None))[2]
            version.refused = decision is False
            version.waits = version.waits and decision is None
            version.body = read_body(contents, version) if version.digest else None
        find_places(versions)
    return entries, erased_chats


def read_body(contents, version):
    try:
        body = json.loads(contents[version.digest])
        for name, empty in (("text", ""), ("files", {}), ("fields", {}), ("tags", []), ("by", {})):
            if not isinstance(body.setdefault(name, empty), type(empty)):
                raise ValueError("this is something else")
        body["space"], body["name"] = str(body["space"]), str(body["name"])
        return body
    except BAD:
        day = moment(version.at)
        report(f"The content of a version from {day} is missing or damaged (kind: {version.kind}).")
        return None


def newest(versions, good):
    """The good versions that no later good one took the place of, the newest first."""
    known = {v.id: v for v in versions}
    replaced, open_ones = set(), [v for v in versions if good(v)]
    while open_ones:
        for parent in open_ones.pop().parents:
            if parent in known and parent not in replaced:
                replaced.add(parent)
                open_ones.append(known[parent])
    found = [v for v in versions if good(v) and v.id not in replaced]
    return sorted(found, key=lambda v: (v.at, v.id), reverse=True)


def find_places(versions):
    """Say in which folder each version of an entry belongs. Without a word from here it is `older`."""
    for v in versions:
        if not v.counts:
            v.note = "ignored, because this computer did not belong to the brain any more"
        elif v.refused or v.waits:
            v.note = "refused" if v.refused else "never decided"
    # An entry keeps the kind that it was made with.
    first = min(versions, key=lambda v: (not v.counts, bool(v.parents), v.at, v.id))
    valid = [v for v in versions if v.counts and v.kind == first.kind]
    for v in newest(valid, lambda v: not v.refused):
        if v.waits:
            v.place, v.mark, v.note = "waiting", "", ""
    in_use = [v for v in valid if not v.refused and not v.waits]
    tips = newest(valid, lambda v: not v.refused and not v.waits)
    for number, v in enumerate(v for v in tips if v.body):
        v.place, v.mark = "now", " other" if number else ""
    with_content = [v for v in in_use if v.body]
    if with_content and not any(v.digest for v in tips):
        v = max(with_content, key=lambda v: (v.at, v.id))
        v.place, v.mark = "deleted", ""
        v.note = f"deleted on {moment(tips[0].at)} {author(tips[0].by)}"


# --- Writing the files ---


def author(by):
    by = by if isinstance(by, dict) else {}
    agent = one_line(by.get("agent", "unknown"))
    return {
        "person": "by you",
        "agent": f"by the agent {agent}",
        "import": f"from the files of the agent {agent}",
        "folder": "by a change in the brain folder",
    }.get(str(by.get("how")), "by somebody")


def safe(path):
    """A path without anything that has a special meaning on Windows, Mac or Linux."""
    parts = []
    for part in path.split("/"):
        part = "".join(c for c in part if c in JOINERS or unicodedata.category(c) not in "Cc Cf")
        part = re.sub(r'[\\:*?"<>|]', "_", part.encode()[:150].decode(errors="ignore"))
        part = part.rstrip(". ")
        seen = part.translate(dict.fromkeys(map(ord, JOINERS)))
        if not seen or re.match(r"(?i)(con|prn|aux|nul|(com|lpt)[\d¹²³])(\.|$)|\.git$", seen):
            part = "_" + part
        parts.append(part)
    return "/".join(parts)


def slug(title):
    """A file name made from a title in any language, as in the brain folder."""
    title = "".join(c for c in title.lower() if unicodedata.category(c) != "Cf")
    words = [""]
    for c in unicodedata.normalize("NFC", title):
        category = unicodedata.category(c)[0]
        if category in "LN" or (category == "M" and words[-1]):
            words[-1] += c
        elif words[-1]:
            words.append("")
    name = "-".join(word for word in words if word)
    short = name.encode()[:120].decode(errors="ignore")[:60]
    if short != name and name[len(short)] != "-" and short.rfind("-") >= len(short) // 2:
        short = short.rpartition("-")[0]
    return safe(short.strip("-") or "untitled")


class Result:
    """The folder for the readable files. No file that is there already is ever replaced."""

    def __init__(self, folder, copy):
        folder = folder.resolve()
        if copy.resolve() in folder.parents:
            sys.exit("Please choose a folder outside of the encrypted copy.")
        try:
            folder.mkdir(mode=0o700, parents=True, exist_ok=True)
            is_empty = not any(folder.iterdir())
        except OSError as error:
            sys.exit(f"The folder {folder} can't be used: {error.strerror}")
        if not is_empty:
            sys.exit(f"The folder {folder} is not empty. Please choose a new one.")
        # Windows accepts long paths only when they are written like this.
        is_local = os.name == "nt" and not str(folder).startswith("\\\\")
        self.folder = Path("\\\\?\\" + str(folder)) if is_local else folder
        self.used = set()

    def free(self, stem, ending):
        """A path that nothing else has, also where upper and lower case are the same."""
        for number in count(1):
            path = f"{stem}{ending}" if number == 1 else f"{stem}-{number}{ending}"
            if path.lower() not in self.used:
                self.used.add(path.lower())
                return path

    def write(self, stem, ending, data):
        path = self.free(stem, ending)
        target = self.folder / path
        try:
            target.parent.mkdir(parents=True, exist_ok=True)
            with open(target, "xb") as file:
                file.write(data)
        except OSError as error:
            report(f"{path} can't be written: {error.strerror}")
        return path


def as_json(value):
    return json.dumps(value, ensure_ascii=False, separators=(",", ":"))


def markdown(item, version):
    """The same text as in the brain folder."""
    body = version.body
    lines = ["---", f"id: {item}", f"title: {as_json(body['name'])}"]
    if body["tags"]:
        lines.append(f"tags: {as_json(body['tags'])}")
    if version.kind == "task":
        lines.append(f"state: {body['fields'].get('state', 'open')}")
    text = body["text"].replace("\r\n", "\n").lstrip("\n").rstrip()
    return "\n".join([*lines, "---", "", text, ""]).encode()


def write_version(result, contents, item, version):
    """Write the file or the files of a version. Returns the path of the main one."""
    body, kind, mark = version.body, version.kind, version.mark
    area = f"{version.place}/{safe(body['space'])}"
    folder = f"{area}/{FOLDERS.get(kind, safe(kind))}"
    text, files = body["text"].encode(), {}
    for path, file in body["files"].items():
        if file["blob"] in contents:
            files[path] = contents[file["blob"]]
        else:
            report(f"The file {path} of the entry \"{body['name']}\" is missing or damaged.")
    if kind == "skill":
        folder = result.free(f"{folder}/{safe(body['name'].replace('/', '_'))}{mark}", "")
        main = result.write(f"{folder}/SKILL", ".md", text)
        for path, data in files.items():
            stem, ending = os.path.splitext(safe(path))
            result.write(f"{folder}/{stem}", ending, data)
        return main
    if kind == "agent-file":
        agent = body["fields"].get("agent", "other")
        stem, ending = os.path.splitext(safe(f"{agent}/{body['name']}"))
        return result.write(f"{folder}/{stem}{mark}", ending, files.get("content", text))
    if kind == "tool":
        return result.write(f"{folder}/{slug(body['name'])}{mark}", ".json", text)
    if kind in FOLDERS:
        return result.write(f"{folder}/{slug(body['name'])}{mark}", ".md", markdown(item, version))
    # The settings of an area, or something that only a newer Mytopus knows.
    stem = f"{area}/area" if kind == "space" else f"{folder}/{slug(body['name'])}"
    data = json.dumps(body, ensure_ascii=False, indent=2).encode()
    return result.write(f"{stem}{mark}", ".json", data)


def write_entries(result, contents, entries, names):
    """Write all versions, and a list of them. Returns how many entries are in use."""
    found = [(item, v) for item, versions in entries.items() for v in versions if v.body]
    # In this order, entries with the same name get the same numbers as in the brain folder.
    found.sort(key=lambda pair: (str(pair[1].body.get("created")).zfill(20), pair[0]))
    lines = []
    for item, version in found:
        try:
            path = write_version(result, contents, item, version)
        except BAD:
            report(f"A version of the entry \"{version.body['name']}\" is damaged.")
            continue
        who = f"{author(version.body['by'])} on {names.get(version.dev, 'an unknown computer')}"
        note = f" ({version.note})" if version.note else ""
        lines.append((version.at, f"{moment(version.at)}  {path}  {who}{note}\n"))
    result.write("list", ".txt", "".join(line for _, line in sorted(lines)).encode())
    return sum(1 for _, version in found if version.place == "now" and not version.mark)


def write_chats(result, copy, names, erased):
    files = defaultdict(list)
    for path in copy.files("chats"):
        name = re.fullmatch(r"([0-9a-f]+)-([0-9]+)", path.stem)
        if name and name[1] not in erased:
            files[name[1]].append((int(name[2]), path))
    written = 0
    for versions in files.values():
        # Each file has the whole chat. An older one is only there if it could not be deleted.
        for _, path in sorted(versions, reverse=True):
            try:
                _, head, *messages = copy.records(path) or [None]
                started = head.get("started")
                day = "no-date" if started is None else moment(started, "%Y-%m-%d")
                text = chat_text(head, messages, names).encode()
                result.write(f"chats/{day}-{slug(head['title'])}", ".md", text)
                written += 1
                break
            except BAD:
                report(f"The chat {path.name} can't be read.")
    return written


def chat_text(head, messages, names):
    lines = [f"# {one_line(head['title'])}", ""]
    lines += [f"- Agent: {head['agent']}", f"- Area: {head['area']}"]
    lines.append(f"- Computer: {names.get(head['computer'], 'unknown')}")
    if head.get("folder"):
        lines.append(f"- Folder: {head['folder']}")
    if head.get("only_summary"):
        lines.append("- Only the first request and the last answer were kept.")
    for message in messages:
        tool = f"Tool: {message['tool']}" if message.get("tool") else "Tool"
        who = {"user": "You", "assistant": head["agent"]}.get(message["role"], tool)
        lines += ["", f"## {who}", "", message["text"].strip()]
    return "\n".join([*lines, ""])


def main():
    about = "Opens the encrypted copy of a Mytopus brain without Mytopus."
    parser = argparse.ArgumentParser(description=about)
    parser.add_argument("copy", type=Path, help='the folder "Mytopus encrypted copy"')
    parser.add_argument("kit", help="a text file with your recovery key, or - to type the key")
    parser.add_argument("result", type=Path, help="a new folder for the readable files")
    parser.add_argument("--age", default="age", help="where the program age is")
    args = parser.parse_args()
    for output in (sys.stdout, sys.stderr):
        output.reconfigure(errors="replace")

    inside = args.copy / "Mytopus encrypted copy"
    folder = inside if (inside / "keys").is_dir() else args.copy
    if not (folder / "keys").is_dir():
        sys.exit(f"There is no encrypted copy of Mytopus in {args.copy}.")
    try:
        if args.kit == "-":
            kit = input("Your recovery key: ")
        else:
            kit = Path(args.kit).read_text("utf-8-sig", "replace")
    except (OSError, EOFError) as error:
        sys.exit(f"The recovery key can't be read: {error}")
    copy = Copy(folder, read_kit(kit), find_age(args.age))
    result = Result(args.result, folder)

    print("The recovery key fits. Opening the files, this can take some minutes ...")
    brain, names = read_first(copy)
    changes, contents = read_packs(copy, brain)
    last = read_computers(changes, names)
    if brain is None:
        report("brain.age is missing or damaged, so nobody can say which computers belong here.")
        for change in changes.values():
            names.setdefault(change.dev, "a computer without a name")
    find_gaps(changes, names, last)
    entries, erased_chats = read_versions(changes, contents, names, last)
    in_use = write_entries(result, contents, entries, names)
    chats = write_chats(result, copy, names, erased_chats)

    text = "There were no problems."
    if problems:
        text = "\n".join(["Problems:", *(f"- {problem}" for problem in problems)])
    today = datetime.now().strftime("%Y-%m-%d")
    result.write("READ-ME", ".txt", READ_ME.format(day=today, problems=text).encode())
    print(f"Done: {in_use} entries and {chats} chats, and their older versions.")
    print(text)
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
