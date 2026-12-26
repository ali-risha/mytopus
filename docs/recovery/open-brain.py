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
from bisect import bisect_left
from collections import Counter, defaultdict
from datetime import datetime
from graphlib import TopologicalSorter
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
# What a change can do. The first three decide about who belongs to the brain.
ABOUT_MEMBERS = ("device-add", "device-remove", "recovery-set")
OTHERS = ("put", "delete", "forget", "forget-chat", "approve", "reject", "epoch")
# No file of the copy has more than this in it.
MAX_UNPACKED = 64 * 1024 * 1024
# Mytopus refuses a change with a longer text, or with a time after the year 9999.
MAX_CHANGE, MAX_TIME = 1024 * 1024, 253_402_300_799_999
# Nobody sees these two characters, but some emoji and Persian words need them.
JOINERS = "\u200c\u200d"
# What a damaged or made-up record can lead to.
BAD = (ValueError, KeyError, TypeError, AttributeError, OverflowError, RecursionError)

READ_ME = """\
Your brain, opened without Mytopus on {day}

The files in this folder are not encrypted. Keep them safe, and delete them when you don't need
them any more.

now          everything as it was in the end
waiting      what was new or changed, and still waited for your OK
deleted      deleted entries with their last content
older        earlier versions, and what you had refused
chats        saved chats
not-trusted  what does not count, with a folder for each computer that it comes from
list.txt     every version with its day, its author and its computer

When two computers had changed the same entry at the same time, "now" has both versions. The older
one has "other" in its name. Mytopus shows them as one text if they fit together.

In "not-trusted" is what a computer wrote when it did not belong to the brain any more, or never
did. Somebody else could have written it, for example on a stolen computer. Read it with care, and
don't give it to an agent: skills and connections to tools can start programs. But if a computer
was removed and you did not want that, then look there for what is missing.

{members}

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


def signer_id(kind, key):
    """The id of a computer (kind "device") or of a recovery kit (kind "kit")."""
    return digest(f"mytopus/{kind}-id/v1", f"{key['sign']}\n{key['age']}")[:32]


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
        self.key_ids = set()
        self.closed = []  # the names of the files that none of the keys opens
        complaint = "there are no files in the folder keys"
        for path in self.files("keys"):
            data, error = self.decrypt(path, [kit])
            if data is None:
                complaint = error
                continue
            key = data.decode(errors="replace").splitlines()
            # If one key is nonsense, then age does not use the others either. So try it.
            if self.decrypt(path, [kit, *key])[0] is None:
                report(f"{path.name} is damaged.")
            else:
                self.keys += key
                self.key_ids.add(path.stem.partition("-")[0])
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
        if text is None and "no identity matched" in error:
            self.closed.append(path.name)
            return []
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


def read_first(text):
    """The first record: the id of the brain, and its first computer, recovery kit and key."""
    first = json.loads(text)
    return SimpleNamespace(
        brain=digest("mytopus/genesis/v1", text),
        at=int(first["at"]),
        key=str(first["key"]),
        name=str(first["name"]),
        device=signer_id("device", first["device"]),
        kit=signer_id("kit", first["recovery"]),
    )


def hashes(ids):
    """The ids of some changes, as they are written in another one."""
    if not isinstance(ids, list) or not all(re.fullmatch("[0-9a-f]{64}", one) for one in ids):
        raise ValueError("these are no ids of changes")
    return set(ids)


def read_change(text):
    """A change, or nothing if only a newer Mytopus can read it. It names earlier ones in three
    places, always with the one who signed them: `prev` are the last ones of its own author, `seen`
    the last ones of all others, and `last` those that still count of somebody whom it shuts out."""
    change = json.loads(text)
    if int(change["v"]) > 1:
        return None
    do = dict(change["do"])
    dev, what, brings, last = str(change["dev"]), str(do["t"]), None, {}
    if what == "device-add":
        brings = signer_id("device", do["key"])
    elif what == "device-remove":
        last = {do["device"]: do["last"]}
    elif what == "recovery-set":
        brings, last = signer_id("kit", do["key"]), do["old"]
    prev = hashes(change.get("prev", []))
    seen = {signer: hashes(ids) for signer, ids in change.get("seen", {}).items()}
    last = {signer: hashes(ids) for signer, ids in last.items()}
    at = int(change["at"])
    return SimpleNamespace(
        id=digest("mytopus/op-id/v1", text),
        dev=dev,
        seq=int(change["seq"]),
        at=at,
        is_possible=0 <= at <= MAX_TIME and len(text.encode()) <= MAX_CHANGE,
        do=do,
        what=what,
        brings=brings,
        prev=prev,
        seen=seen,
        last=last,
        named=[(dev, prev), *seen.items(), *last.items()],
        counts=False,
    )


def read_content(record):
    text = record.get("text")
    data = base64.b64decode(record["base64"]) if text is None else text.encode()
    if hashlib.sha256(bytes.fromhex(record["salt"]) + data).hexdigest() != record["blob"]:
        raise ValueError("this is not the content that belongs here")
    return data


def read_packs(copy, first):
    """All changes and all contents, by their ids. The same one can be in several packs."""
    changes, contents = {}, {}
    for path in copy.files("packs"):
        for record in copy.records(path):
            try:
                if "op" in record:
                    change = read_change(record["op"])
                    if change is None or change.what not in ABOUT_MEMBERS + OTHERS:
                        report("A newer Mytopus has made changes that this script can't read.")
                    if change:
                        changes[change.id] = change
                elif "blob" in record:
                    contents[record["blob"]] = read_content(record)
                elif first and record.get("vault", first.brain) != first.brain:
                    report(f"{path.name} belongs to another brain.")
                    break
            except BAD:
                report(f"A record in {path.name} is damaged.")
    return changes, contents


# --- Working out who belongs to the brain, and which changes count ---


class Members:
    """The rules 1 to 8 from the part "Who belongs to the brain" of docs/design.md, in its words.

    A signer is a computer or a recovery kit. A cut is a change that shuts out some signers. Only
    the cuts and the changes that bring in a signer decide about members. Each of these has a bit of
    its own, so that a set of them is one large number: a | b is what is in one of two sets, a & b
    is what is in both, and a & ~b is what is only in the first one."""

    def __init__(self, changes, first):
        self.is_complete = first is not None
        self.first = {first.device, first.kit} if first else set()
        self.kinds = {first.device: "device", first.kit: "kit"} if first else {}
        self.unsure = set()  # signers of whom nobody knows who has brought them in
        self.taken = {}  # the changes that are taken in, each one after all that it names
        self.deciding = []  # those of them that decide about members, in the same order
        self.added = {}  # for each signer the changes that bring it in
        self.take_in(changes)
        self.find_gaps()
        self.find_hits()
        self.settle()
        self.find_reasons()

    def take_in(self, changes):
        """Rules 1 to 3: find out what each change has seen, and leave out what can't be right."""
        names = {c.id: {name for _, ids in c.named for name in ids} for c in changes.values()}
        there = {one: [name for name in ids if name in changes] for one, ids in names.items()}
        for change in map(changes.get, TopologicalSorter(there).static_order()):
            known = [self.taken[name] for name in there[change.id] if name in self.taken]
            change.bit, change.past = 0, 0
            for one in known:
                change.past |= one.past | one.bit
            # Whoever is from the first record does not need anybody to be brought in.
            is_first = change.dev in self.first
            adds = [] if is_first else self.added.get(change.dev, [])
            change.brought_by = [add for add in adds if add.bit & change.past]
            is_open = len(there[change.id]) < len(names[change.id])
            change.has_gap = is_open or any(one.has_gap for one in known) or not self.is_complete
            if len(known) < len(there[change.id]) or not self.can_be_right(change):
                continue
            if not is_first and not change.brought_by:
                # What has brought in the author is probably among the things that are missing.
                self.first.add(change.dev)
                self.unsure.add(change.dev)
            self.taken[change.id] = change
            if change.what in ABOUT_MEMBERS:
                change.bit = 1 << len(self.deciding)
                self.deciding.append(change)
            if change.brings:
                self.added.setdefault(change.brings, []).append(change)
                self.kinds[change.brings] = "device" if change.what == "device-add" else "kit"

    def can_be_right(self, change):
        """Rule 3, but without the signatures and the keys."""
        numbers = [self.taken[name].seq for name in change.prev if name in self.taken]
        number = max(numbers, default=0) + 1
        is_open = len(numbers) < len(change.prev)
        return (
            change.is_possible
            and (change.dev in self.first or change.brought_by or change.has_gap)
            and (change.seq == number or is_open and change.seq > number)
            and not change.seen.get(change.dev)
            and all(
                self.taken[name].dev == signer
                for signer, ids in change.named
                for name in ids
                if name in self.taken
            )
        )

    def find_gaps(self):
        """Nothing is missing in a complete copy. In a damaged one, the last changes before a gap
        take the place of those that are missing. Otherwise a cut would hit too much if it gives a
        missing change as the last one that counts."""
        logs = defaultdict(lambda: defaultdict(list))
        for change in self.taken.values():
            logs[change.dev][change.seq].append(change.id)
        ends = {dev: next(n for n in count(1) if n not in log) for dev, log in logs.items()}
        self.gaps = {}
        for change in self.taken.values():
            for signer, ids in change.named:
                for name in ids:
                    # Only the next change in the same log says which number a missing one has.
                    is_next = signer == change.dev
                    if name in self.taken or name in self.gaps and not is_next:
                        continue
                    seq = change.seq - 1 if is_next else ends.get(signer, 1)
                    self.gaps[name] = SimpleNamespace(id=name, dev=signer, seq=seq, bit=0, prev=[])
        self.numbers = {dev: sorted(log) for dev, log in logs.items()}
        for gap in self.gaps.values():
            before = bisect_left(self.numbers.get(gap.dev, []), gap.seq)
            if before:
                gap.prev = logs[gap.dev][self.numbers[gap.dev][before - 1]]

    def find_hits(self):
        """Rule 4: the cuts that name a signer, and the cuts that hit a change."""
        self.named = defaultdict(int)
        spared = defaultdict(int)  # the cuts that leave a change alone: it is a last one, or before
        for cut in self.deciding:
            kind = "kit" if cut.what == "recovery-set" else "device"
            for signer, ids in cut.last.items():
                # A kit in the place of a computer means nobody, and the other way round.
                if self.kinds.setdefault(signer, kind) == kind:
                    self.named[signer] |= cut.bit
                for name in ids:
                    spared[name] |= cut.bit
        # Go through the logs from the end to the beginning.
        everything = [*self.taken.values(), *self.gaps.values()]
        for change in sorted(everything, key=lambda change: change.seq, reverse=True):
            for name in change.prev:
                spared[name] |= spared[change.id]
            change.hit_by = self.named[change.dev] & ~spared[change.id] & ~change.bit

    def settle(self):
        """Rules 5 to 7. In the beginning nothing counts, and all cuts hold. In each round more can
        count and less can hold, until nothing changes any more.

        Rule 6 has a question for each cut: does it still stand if some others are applied? Here all
        questions are answered together. A change falls in the questions in which something is
        applied that hits it. It stands in the others, if what brought in its author stands."""
        everything = (1 << len(self.deciding)) - 1
        self.counting, self.holding = 0, everything
        for change in self.deciding:
            change.falls = 0
        while True:
            before = self.counting
            for change in self.deciding:
                if self.does_count(change):
                    self.counting |= change.bit
            if self.counting == before:
                break
            self.holding = 0
            for change in self.deciding:
                for cut in self.those_in(change.hit_by & self.counting & ~before):
                    # It is applied in the questions about all cuts that it has seen. If it is signed
                    # with a kit, it is applied in all questions.
                    change.falls |= everything if self.is_kit(cut.dev) else cut.past
                change.stands = everything if change.dev in self.first else 0
                for add in change.brought_by:
                    change.stands |= add.stands
                change.stands &= ~change.falls
                self.holding |= change.stands & change.bit
        for change in self.taken.values():
            change.counts = self.does_count(change)

    def those_in(self, bits):
        """The changes in a set."""
        while bits:
            lowest = bits & -bits
            yield self.deciding[lowest.bit_length() - 1]
            bits &= ~lowest

    def does_count(self, change):
        """Rule 7. Of what a kit has signed, only the changes about members can count."""
        is_in = change.dev in self.first or any(a.bit & self.counting for a in change.brought_by)
        can_count = change.bit or not self.is_kit(change.dev)
        return bool(is_in and can_count and not change.hit_by & self.holding)

    def find_reasons(self):
        """Rule 8: for everybody who is out, the most important reason. One that counts goes first,
        then the oldest. If it does not count, then none does, and the signer is contested."""
        for change in self.deciding:
            change.against = change.hit_by & self.holding
            for add in change.brought_by:
                change.against |= add.against
        self.out = {}
        for signer in [*self.first, *self.added]:
            reasons = self.named[signer] & self.holding
            if not self.was_in(signer):
                for add in self.added[signer]:
                    reasons |= add.against
            if reasons:
                cuts = self.those_in(reasons)
                self.out[signer] = min(cuts, key=lambda cut: (not cut.counts, cut.at, cut.id))

    def was_in(self, signer):
        """Whether the first record or a change that counts brings in this signer."""
        return signer in self.first or any(add.counts for add in self.added.get(signer, []))

    def belongs(self, signer):
        return self.was_in(signer) and signer not in self.out

    def is_contested(self, signer):
        return signer in self.out and not self.out[signer].counts

    def is_kit(self, signer):
        return self.kinds.get(signer) == "kit"

    def missing(self):
        """How many changes of each signer are missing at least, without those that would not count
        anyway."""
        found = defaultdict(list)
        for gap in self.gaps.values():
            if not gap.hit_by & self.holding:
                found[gap.dev].append(gap.seq)
        for signer, gaps in found.items():
            there = bisect_left(self.numbers.get(signer, []), max(gaps) + 1)
            yield signer, max(len(gaps), max(gaps) - there)


def find_names(members, changes, first):
    """The names of all computers and kits. Whoever adds a computer can write any name, so if two
    have the same one, whoever does not belong to the brain also gets the start of the id."""
    found = {}
    if first:
        found = {first.device: first.name, first.kit: kit_name(first.at)}
    for signer, adds in members.added.items():
        add = min(adds, key=lambda add: (not add.counts, add.at, add.id))
        name = add.do.get("name", "") if add.what == "device-add" else kit_name(add.at)
        found.setdefault(signer, name)
    for change in changes.values():
        kind = "recovery kit" if members.is_kit(change.dev) else "computer"
        found.setdefault(change.dev, f"an unknown {kind}")
    names, used = {}, set()
    for signer in sorted(found, key=lambda s: (not members.belongs(s), not members.was_in(s))):
        # The names are shown in quotation marks, so there must not be any in them.
        name = re.sub('["\u00ab\u00bb\u201c-\u201f]', "", one_line(found[signer]))
        name = "".join(c for c in name if c in JOINERS or unicodedata.category(c) != "Cf")
        name = name[:60].strip() or "Computer"
        while folder_of(name).lower() in used:
            name = f"{name} ({one_line(signer)[:8]})"
        used.add(folder_of(name).lower())
        names[signer] = name
    return names


def kit_name(at):
    return f"the recovery kit from {moment(at, '%Y-%m-%d')}"


def folder_of(name):
    return safe(name.replace("/", "_"))


def tell_about_members(members, changes, names):
    """Say in words who belongs to the brain and who does not. What is not clear is a problem."""

    def call(signer):
        name = names.get(signer, "an unknown computer")
        return name if members.is_kit(signer) else f'"{name}"'

    computers = [call(s) for s in names if members.belongs(s) and not members.is_kit(s)]
    lines = [f"These computers belong to the brain: {', '.join(computers) or 'none'}."]
    for signer in members.unsure:
        report(f"Something is missing, so nobody can say whether {call(signer)} belongs here.")
    for signer in filter(members.out.get, names):
        cut = members.out[signer]
        whom = "it" if signer in cut.last else " and ".join(map(call, cut.last))
        did = "replaced" if cut.what == "recovery-set" else "removed"
        what = f"{call(cut.dev)} has {did} {whom} on {moment(cut.at, '%Y-%m-%d')}"
        if members.is_contested(signer):
            report(
                f"Nobody can say whether {call(signer)} belongs to the brain: {what}, but does not "
                "belong to it itself."
            )
        elif members.was_in(signer):
            lines.append(f"{call(signer)} does not belong to it any more: {what}.")
        else:
            lines.append(
                f"{call(signer)} never belonged to it, because whoever has added it did not belong "
                "to it either."
            )
    if any(map(members.is_contested, names)):
        report(
            'So some or all of what they did is left out of "now". It is in "not-trusted", as far '
            "as this copy has it. It could be wrong to trust it, because one of them could be "
            "somebody with a stolen computer."
        )
    for signer, number in members.missing():
        report(f"Changes from {call(signer)} are missing: at least {number}")
    refused = Counter(change.dev for change in changes.values() if change.id not in members.taken)
    for signer, number in refused.items():
        report(f"Changes from {call(signer)} can't be right and don't count: {number}")
    return "\n".join(line[0].upper() + line[1:] for line in lines)


def tell_about_closed_files(copy, changes, first, names):
    """Say why none of the keys opens some of the files. After a theft that can be normal: whoever
    has the stolen computer makes a new key, and the kits that came later never get that one."""
    if not copy.closed:
        return ""
    made = {str(c.do.get("key")): c for c in changes.values() if c.what == "epoch" and not c.counts}
    good = {str(c.do.get("key")) for c in changes.values() if c.what == "epoch" and c.counts}
    good |= {first.key} if first else set()
    makers = {f'"{names[c.dev]}"' for key, c in made.items() if key not in good | copy.key_ids}
    if makers and good <= copy.key_ids:
        return (
            "\nThis recovery kit never got the key for some files, so they stay closed: "
            f"{len(copy.closed)}. {' and '.join(sorted(makers))} had made that key, but this does "
            "not count."
        )
    for name in copy.closed:
        report(f"{name} can't be opened with the keys of this recovery kit.")
    report(
        "Either these files are damaged, or one is missing in the folder keys, or somebody has put "
        "them there who does not belong to the brain."
    )
    return ""


# --- Working out what the brain looks like ---


def read_versions(changes, contents, names):
    """All versions of all entries, by entry, and the ids of the chats that were erased."""
    entries, decisions, erased, erased_chats = defaultdict(list), {}, set(), set()
    erased_in_vain = {}  # entries, and who had them erased with a change that does not count
    for change in changes.values():
        do, what = change.do, change.what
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
                    counts=change.counts,
                    place="older",
                    mark=moment(change.at, " %Y-%m-%d-%H%M%S"),
                    note="",
                )
                entries[str(do["item"])].append(version)
            elif what == "forget" and not change.counts:
                erased_in_vain[do["item"]] = names[change.dev]
            elif what == "forget":
                erased.add(do["item"])
            elif what == "forget-chat" and change.counts:
                erased_chats.add(do["chat"])
            elif what in ("approve", "reject") and change.counts:
                decision = (change.at, change.id, what == "approve")
                decisions[do["op"]] = max(decision, decisions.get(do["op"], decision))
        except BAD:
            report(f"The change {change.id[:8]} is damaged.")
    # Erased entries are left out, even if their content is still somewhere in the copy.
    entries = {item: versions for item, versions in entries.items() if item not in erased}
    for item, versions in entries.items():
        for version in versions:
            decision = decisions.get(version.id, (0, "", None))[2]
            version.refused = decision is False
            version.waits = version.waits and decision is None
            version.body = read_body(contents, version) if version.digest else None
            # Mytopus does not send the content of a change that does not count.
            if version.digest and version.counts and not version.body:
                day, eraser = moment(version.at), erased_in_vain.get(item)
                why = f' "{eraser}" had it erased, but does not count any more.' if eraser else ""
                what = f"The content of a version from {day} is missing or damaged"
                report(f"{what} (kind: {version.kind}).{why}")
        find_places(versions, names)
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


def find_places(versions, names):
    """Say in which folder each version of an entry belongs. Without a word from here it is `older`."""
    last = {}
    for v in sorted(versions, key=lambda v: (v.at, v.id)):
        if not v.counts:
            v.place = f"not-trusted/{folder_of(names[v.dev])}"
            v.note = "does not count, and waited for your OK" if v.waits else "does not count"
            if v.body:
                last[v.dev] = v
        elif v.refused or v.waits:
            v.note = "refused" if v.refused else "never decided"
    for v in last.values():
        v.mark = ""
    counting = [v for v in versions if v.counts]
    if not counting:
        return
    # An entry keeps the kind that it was made with.
    first = min(counting, key=lambda v: (bool(v.parents), v.at, v.id))
    valid = [v for v in counting if v.kind == first.kind]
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
        who = f"{author(version.body['by'])} on {names[version.dev]}"
        note = f" ({version.note})" if version.note else ""
        lines.append((version.at, f"{moment(version.at)}  {path}  {who}{note}\n"))
    result.write("list", ".txt", "".join(line for _, line in sorted(lines)).encode())
    return sum(1 for _, version in found if version.place == "now" and not version.mark)


def write_chats(result, copy, members, names, erased):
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
                seal, head, *messages = copy.records(path) or [None]
                started = head.get("started")
                day = "no-date" if started is None else moment(started, "%Y-%m-%d")
                text = chat_text(head, messages, names).encode()
                # If a computer is removed, another one signs its chats again.
                is_good = members.belongs(seal["by"])
                name = names.get(seal["by"], "an unknown computer")
                folder = "chats" if is_good else f"not-trusted/{folder_of(name)}/chats"
                result.write(f"{folder}/{day}-{slug(head['title'])}", ".md", text)
                if is_good:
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
    try:
        first = read_first(copy.records(folder / "brain.age", packed=False)[0]["genesis"])
    except (IndexError, *BAD):
        first = None
        report("brain.age is missing or damaged, so nobody can say which computers belong here.")
    changes, contents = read_packs(copy, first)
    members = Members(changes, first)
    names = find_names(members, changes, first)
    who = tell_about_members(members, changes, names)
    entries, erased_chats = read_versions(changes, contents, names)
    in_use = write_entries(result, contents, entries, names)
    chats = write_chats(result, copy, members, names, erased_chats)
    who += tell_about_closed_files(copy, changes, first, names)

    text = "There were no problems."
    if problems:
        text = "\n".join(["Problems:", *(f"- {problem}" for problem in problems)])
    today = datetime.now().strftime("%Y-%m-%d")
    read_me = READ_ME.format(day=today, members=who, problems=text)
    result.write("READ-ME", ".txt", read_me.encode())
    print(f"Done: {in_use} entries and {chats} chats, and their older versions.")
    print(f"{who}\n{text}")
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
