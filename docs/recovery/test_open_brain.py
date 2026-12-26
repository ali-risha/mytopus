#!/usr/bin/env python3
"""Tests open-brain.py with a made-up brain: what comes out has to be what went in.

    cargo run -p mytopus-core --example sample_storage -- sample
    python docs/recovery/test_open_brain.py sample [--age PATH]

It needs the program "age", version 1.3.0 or newer, and nothing else.
"""

import argparse
import base64
import importlib.util
import json
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

SCRIPT = Path(__file__).with_name("open-brain.py")


def check(what, is_right):
    print(("ok      " if is_right else "WRONG   ") + what)
    if not is_right:
        check.failed = True


check.failed = False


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


def compare(result, expected):
    found = tree(result)
    compare_now(found, expected)
    for folder, texts in expected["texts"].items():
        for text in texts:
            places = {path.split("/")[0] for path, data in found.items() if text.encode() in data}
            check(f'"{text}" is in {folder} and nowhere else', places == {folder})
    erased = expected["erased"].lower().encode()
    left = [path for path, data in found.items() if erased in (path.encode() + data).lower()]
    check("nothing is left of what was erased", not left)
    chats = [data.decode() for path, data in found.items() if path.startswith("chats/")]
    check(f"there are {len(expected['chats'])} chats", len(chats) == len(expected["chats"]))
    for chat in expected["chats"]:
        parts = [f"# {chat['title']}\n", f"- Area: {chat['area']}\n", *chat["texts"]]
        is_there = any(all(part in text for part in parts) for text in chats)
        check(f'the chat "{chat["title"]}" of the area {chat["area"]} is there', is_there)
    names = found["list.txt"].decode()
    check("the list names all computers", all(f" on {n}" in names for n in expected["computers"]))


def check_kits(kit):
    """All the ways in which somebody could type or save a key."""
    spec = importlib.util.spec_from_file_location("open_brain", SCRIPT)
    script = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(script)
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


def check_damage(sample, folder, age):
    """What is left has to come out, and the person has to be told about the rest."""
    copy = folder / "damaged"
    shutil.copytree(sample / "copy", copy)
    packs = sorted((copy / "packs").glob("*.age"), key=lambda path: path.stat().st_size)
    packs[0].write_bytes(packs[0].read_bytes()[:-20])
    packs[1].write_bytes(b"this is not an encrypted file")
    (copy / "brain.age").unlink()
    chat = next((copy / "chats").glob("*.age"))
    data = bytearray(chat.read_bytes())
    data[-100] ^= 1
    chat.write_bytes(data)
    done = run(copy, sample / "kit.txt", folder / "from-damaged", age)
    check("a damaged copy ends with the exit code 1", done.returncode == 1)
    named = [packs[0].name, packs[1].name, "brain.age", chat.name, "are missing: "]
    check("each damage is named", all(name in done.stdout for name in named))
    check("the rest is there", "now/personal/facts/bread.md" in tree(folder / "from-damaged"))


def main():
    parser = argparse.ArgumentParser(description="Tests open-brain.py with a made-up brain.")
    parser.add_argument("sample", type=Path, help="the folder that sample_storage made")
    parser.add_argument("--age", default="age", help="where the program age is")
    args = parser.parse_args()
    sys.stdout.reconfigure(encoding="utf-8")
    expected = json.loads((args.sample / "expected.json").read_text("utf-8"))
    kit = args.sample / "kit.txt"
    before = tree(args.sample / "copy")
    with tempfile.TemporaryDirectory() as folder:
        folder = Path(folder)
        done = run(args.sample / "copy", kit, folder / "result", args.age)
        check(f"the brain opens without problems {done.stderr}", done.returncode == 0)
        compare(folder / "result", expected)
        done = run(args.sample / "copy", kit, folder / "result", args.age)
        check("a folder with files in it is refused", "is not empty" in done.stderr)
        done = run(args.sample / "copy", kit, args.sample / "copy" / "inside", args.age)
        check("a folder inside the copy is refused", "outside of" in done.stderr)
        done = run(args.sample / "copy", args.sample / "old-kit.txt", folder / "old", args.age)
        refused = done.returncode == 1 and "does not open this copy" in done.stderr
        check("the replaced recovery key opens nothing", refused and not (folder / "old").exists())
        check_kits(kit.read_text("utf-8").strip())
        check_damage(args.sample, folder, args.age)
    check("the copy was not changed", tree(args.sample / "copy") == before)
    return 1 if check.failed else 0


if __name__ == "__main__":
    sys.exit(main())
