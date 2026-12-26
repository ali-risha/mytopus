#!/usr/bin/env python3
"""Tests open-brain.py with made-up brains: what comes out has to be what went in.

    cargo run -p mytopus-core --example sample_storage -- sample
    python docs/recovery/test_open_brain.py sample [--age PATH]

It needs the program "age", version 1.3.0 or newer, and nothing else.

The sample also has what Mytopus itself says about who belongs to the brain and which changes count.
The script works that out in its own way, from the rules in docs/design.md. So if both come to the
same result, neither of them has misunderstood the rules.
"""

import argparse
import base64
import importlib.util
import json
import re
import shutil
import subprocess
import sys
import tempfile
from collections import Counter
from pathlib import Path

SCRIPT = Path(__file__).with_name("open-brain.py")
# What the script says about a computer.
WORDS = {
    "in": 'These computers belong to the brain: .*"{}"',
    "out": '"{}" (does not belong to it any more|never belonged to it)',
    "contested": 'Nobody can say whether "{}" belongs to the brain',
}


def check(what, is_right):
    print(("ok      " if is_right else "WRONG   ") + what)
    if not is_right:
        check.failed = True


check.failed = False


def load_script():
    """The script as a module, to look at its parts."""
    spec = importlib.util.spec_from_file_location("open_brain", SCRIPT)
    script = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(script)
    return script


def run(copy, kit, result, age):
    command = [sys.executable, "-B", str(SCRIPT), str(copy), str(kit), str(result), "--age", age]
    return subprocess.run(command, capture_output=True, encoding="utf-8", errors="replace")


def tree(folder):
    """All files in a folder: path and content."""
    files = (path for path in folder.rglob("*") if path.is_file())
    return {path.relative_to(folder).as_posix(): path.read_bytes() for path in files}


def text_of(data):
    """The text of an entry without the lines above it."""
    return data.decode().split("\n---\n\n", 1)[1].rstrip("\n")


def compare_now(found, expected):
    """The folder `now` has to be the brain folder, byte by byte."""
    now = {path[4:]: data for path, data in found.items() if path.startswith("now/")}
    together = expected["together"]
    for path, data in expected["now"].items():
        if path not in together and now.get(path) != base64.b64decode(data):
            check(f"now/{path} is the same", False)
    for path, texts in together.items():
        both = {text_of(now.get(name, b"")) for name in (path, path.replace(".md", " other.md"))}
        check(f"now/{path} has both versions", both == set(texts))
    known = set(expected["now"]) | {path.replace(".md", " other.md") for path in together}
    more = {path for path in now if path not in known and not path.endswith("/area.json")}
    check(f"now has {len(expected['now'])} files and nothing else {sorted(more) or ''}", not more)


def compare(said, result, expected):
    found = tree(result)
    compare_now(found, expected)
    for folder, texts in expected["texts"].items():
        for text in texts:
            places = [path for path, data in found.items() if text.encode() in data]
            is_right = places and all(path.startswith(f"{folder}/") for path in places)
            check(f'"{text}" is in {folder} and nowhere else', is_right)
    for text in expected["nowhere"]:
        word = text.lower().encode()
        left = [path for path, data in found.items() if word in (path.encode() + data).lower()]
        check(f'"{text}" is nowhere', not left)
    chats = [data.decode() for path, data in found.items() if path.startswith("chats/")]
    check(f"there are {len(expected['chats'])} chats", len(chats) == len(expected["chats"]))
    for chat in expected["chats"]:
        parts = [f"# {chat['title']}\n", f"- Area: {chat['area']}\n", *chat["texts"]]
        is_there = any(all(part in text for part in parts) for text in chats)
        check(f'the chat "{chat["title"]}" of the area {chat["area"]} is there', is_there)
    names = found["list.txt"].decode()
    check("the list names all computers", all(f" on {n}" in names for n in expected["listed"]))
    read_me = found["READ-ME.txt"].decode()
    for name, verdict in expected["computers"].items():
        forms = {word: form.format(re.escape(name)) for word, form in WORDS.items()}
        for text in (said, read_me):
            words = {word for word, form in forms.items() if re.search(form, text)}
            check(f'it says in plain words that "{name}" is {verdict}', words == {verdict})
    for text in expected["said"]:
        check(f"it says: {text}", text in said and text in read_me)


def verdicts(members):
    """Who belongs to the brain, in the same words as in the sample."""
    everybody = {*members.first, *members.added}
    is_out = {s: "contested" if members.is_contested(s) else "out" for s in everybody}
    return {s: "in" if members.belongs(s) else is_out[s] for s in everybody}


def compare_rules(script, copy, kit, age, expected):
    """Who belongs to the brain and what counts has to be as in Mytopus. Returns the changes in
    each pack."""
    opened = script.Copy(copy, script.read_kit(kit.read_text("utf-8")), age)
    first = script.read_first(opened.records(copy / "brain.age", packed=False)[0]["genesis"])
    packs = {
        path.name: [script.read_change(r["op"]) for r in opened.records(path) if "op" in r]
        for path in opened.files("packs")
    }
    changes = {change.id: change for pack in packs.values() for change in pack}
    members = script.Members(changes, first)
    counts = {change.id: change.counts for change in members.taken.values()}
    check(
        f"{len(changes)} changes, {len(counts)} are taken in, {sum(counts.values())} count",
        counts == expected["changes"],
    )
    found = verdicts(members)
    check("the same computers and kits belong to the brain", found == expected["signers"])
    return packs


def compare_histories(script, path):
    """The same for random changes without signatures."""
    seen, wrong = Counter(), []
    lines = path.read_text("utf-8").splitlines()
    for number, line in enumerate(lines, 1):
        history = json.loads(line)
        changes = [script.read_change(text) for text, _ in history["changes"]]
        first = script.read_first(history["genesis"])
        members = script.Members({change.id: change for change in changes}, first)
        found = verdicts(members)
        counts = [change.counts for change in changes]
        expected = [does_count for _, does_count in history["changes"]]
        if counts != expected or found != history["signers"]:
            wrong.append(number)
        seen.update(found.values())
        seen.update("counts" if one else "does not count" for one in counts)
    check(f"{len(lines)} random histories have the same result {wrong or ''}", lines and not wrong)
    enough = all(seen[word] >= 100 for word in (*WORDS, "counts", "does not count"))
    check(f"every result is there often enough: {dict(seen)}", enough)


def check_kits(script, kit):
    """All the ways in which somebody could type or save a key."""
    letters = kit[len(script.KEY_START) :]
    groups = " ".join(letters[i : i + 6] for i in range(0, len(letters), 6))
    for name, text in {
        "a whole file": f"MY KIT\r\n\r\n    {kit}\r\n\r\n    {script.KEY_START} {groups}\r\n",
        "groups": f"{script.KEY_START} {groups}",
        "small letters": kit.lower(),
        "only the end": letters,
        "similar letters": letters.replace("0", "O").replace("L", "1").replace("8", "b"),
    }.items():
        check(f"the key can be read from {name}", script.read_kit(text) == kit)


def check_damage(sample, packs, folder, age):
    """What is left has to come out, and the person has to be told about the rest."""
    copy, kit = folder / "damaged", sample / "kit.txt"
    shutil.copytree(sample / "copy", copy)
    # Two packs with a change that counts, that no other pack has, and that later ones name.
    everything = [change for pack in packs.values() for change in pack]
    named = {name for change in everything for _, ids in change.named for name in ids}
    number = Counter(change.id for change in everything)
    needed = [
        name
        for name, pack in packs.items()
        if any(c.counts and c.id in named and number[c.id] == 1 for c in pack)
    ]
    needed.sort(key=lambda name: (len(packs[name]), packs[name][0].at))
    cut, broken = (copy / "packs" / name for name in needed[:2])
    cut.write_bytes(cut.read_bytes()[:-20])
    broken.write_bytes(b"this is not an encrypted file")
    (copy / "brain.age").unlink()
    chat = next((copy / "chats").glob("*.age"))
    data = bytearray(chat.read_bytes())
    data[-100] ^= 1
    chat.write_bytes(data)
    # Whoever knows the public part of the kit can put a key there that is nonsense.
    nonsense = copy / "keys" / f"{'0' * 32}-{'0' * 32}.age"
    command = [age, "--encrypt", "-i", str(kit), "-o", str(nonsense)]
    subprocess.run(command, input=b"AGE-SECRET-KEY-PQ-1NONSENSE\n", check=True)
    done = run(copy, kit, folder / "from-damaged", age)
    check(f"a damaged copy ends with the exit code 1 {done.stderr}", done.returncode == 1)
    for name in (cut.name, broken.name, "brain.age", chat.name, nonsense.name, "are missing: "):
        check(f"it says what is wrong with the copy: {name}", name in done.stdout)
    check("the rest is there", "now/personal/facts/bread.md" in tree(folder / "from-damaged"))


def check_sample(script, sample, folder, age):
    """Open a brain and compare it with what went in. Returns the changes in each pack."""
    expected = json.loads((sample / "expected.json").read_text("utf-8"))
    is_clear = "contested" not in expected["computers"].values()
    done = run(sample / "copy", sample / "kit.txt", folder, age)
    ending = "without problems" if is_clear else "and the script says that something is not clear"
    check(f"the brain opens, {ending} {done.stderr}", done.returncode == (0 if is_clear else 1))
    compare(done.stdout, folder, expected)
    return compare_rules(script, sample / "copy", sample / "kit.txt", age, expected)


def main():
    parser = argparse.ArgumentParser(description="Tests open-brain.py with made-up brains.")
    parser.add_argument("sample", type=Path, help="the folder that sample_storage made")
    parser.add_argument("--age", default="age", help="where the program age is")
    args = parser.parse_args()
    sys.stdout.reconfigure(encoding="utf-8")
    sys.dont_write_bytecode = True
    script = load_script()
    copy, kit = args.sample / "copy", args.sample / "kit.txt"
    before = tree(args.sample)
    with tempfile.TemporaryDirectory() as folder:
        folder = Path(folder)
        packs = check_sample(script, args.sample, folder / "result", args.age)
        print("\nTwo computers that have shut out each other:")
        check_sample(script, args.sample / "quarrel", folder / "quarrel", args.age)
        print("\nThe rules:")
        compare_histories(script, args.sample / "histories.jsonl")
        print("\nWhat can go wrong:")
        done = run(copy, kit, folder / "result", args.age)
        check("a folder with files in it is refused", "is not empty" in done.stderr)
        done = run(copy, kit, copy / "inside", args.age)
        check("a folder inside the copy is refused", "outside of" in done.stderr)
        done = run(copy, args.sample / "old-kit.txt", folder / "old", args.age)
        refused = done.returncode == 1 and "does not open this copy" in done.stderr
        check("the replaced recovery key opens nothing", refused and not (folder / "old").exists())
        check_kits(script, kit.read_text("utf-8").strip())
        check_damage(args.sample, packs, folder, args.age)
    check("the copies were not changed", tree(args.sample) == before)
    return 1 if check.failed else 0


if __name__ == "__main__":
    sys.exit(main())
