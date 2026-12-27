"""Rules for the files of the app that can be checked without a browser. The first ones are about safety."""

import re
from html.parser import HTMLParser
from pathlib import Path

import pytest

from mock.contract import METHODS

UI = Path(__file__).resolve().parents[1]
APP = UI / "app"
JS = sorted(APP.rglob("*.js"))
CSS = sorted((APP / "css").glob("*.css"))
SVG = sorted(APP.rglob("*.svg"))


def name_of(file):
    return file.relative_to(UI).as_posix()


def read(file):
    return file.read_text(encoding="utf-8")


def without_comments(text):
    return re.sub(r"/\*.*?\*/", "", text, flags=re.DOTALL)


def found_in(files, pattern):
    """Every line that has the pattern: file, number, text."""
    return [
        f"{name_of(file)}:{number}: {line.strip()}"
        for file in files
        for number, line in enumerate(read(file).split("\n"), 1)
        if re.search(pattern, line)
    ]


@pytest.mark.parametrize(
    ("what", "pattern"),
    [
        ("HTML from a string", r"(inner|outer)HTML|insertAdjacent|document\.write|ContextualFragment|DOMParser|srcdoc|setHTML|XSLT"),
        ("a script from a string", r"\beval\b|\bFunction\(|setTimeout\(\s*['\"`]|setInterval\(\s*['\"`]|import\(\s*[^'\s]"),
        ("something stays on the computer", r"localStorage|indexedDB|\.cookie\b|\bcaches\b|serviceWorker"),
        ("another way out", r"XMLHttpRequest|WebSocket|EventSource|sendBeacon|importScripts|new Worker|window\.open|\.assign\(location"),
        ("a style as a text", r"cssText|setAttribute\(\s*['\"]style|insertRule|adoptedStyleSheets"),
        ("a handler as a text", r"setAttribute\(\s*['\"]on"),
        ("talking to the console", r"console\.(?!error\()"),
        ("an address of somebody", r"https?://[\w.-]*[a-z0-9]"),
    ],
)
def test_forbidden(what, pattern):
    assert found_in([*JS, *CSS, APP / "index.html"], pattern) == [], what


@pytest.mark.parametrize(
    ("pattern", "allowed"),
    [
        (r"createElement", {"app/lib/dom.js", "app/bridge.js"}),
        (r"\.(append|prepend|before|after|replaceWith|insertBefore|replaceChildren)\(", {"app/lib/dom.js", "app/main.js"}),
        (r"\bfetch\(", {"app/bridge.js"}),
        (r"__TAURI__", {"app/bridge.js"}),
        (r"sessionStorage", {"app/bridge.js"}),
        (r"X-Mytopus-|\bcrypto\b", {"app/bridge.js"}),
        (r"\bhistory\.(\w+State|state|back|forward|go)\b", {"app/bridge.js", "app/lib/router.js"}),
    ],
)
def test_only_in_one_place(pattern, allowed):
    """Few places are easy to check. New ones should be a decision."""
    assert {name_of(file) for file in JS if re.search(pattern, read(file))} <= allowed


class Tags(HTMLParser):
    def __init__(self):
        super().__init__()
        self.tags, self.texts = [], []

    def handle_starttag(self, tag, attrs):
        self.tags.append((tag, dict(attrs)))

    def handle_data(self, data):
        if self.tags and self.tags[-1][0] in ("script", "style"):
            self.texts.append(data.strip())


def test_the_page_has_nothing_inline():
    page = Tags()
    page.feed(read(APP / "index.html"))
    assert not any(page.texts)
    for tag, attributes in page.tags:
        assert tag != "style" and tag != "base"
        assert not [name for name in attributes if name == "style" or name.startswith("on")]
        for name in ("src", "href"):
            if name in attributes:
                assert (APP / attributes[name]).is_file(), attributes[name]
        if tag == "script":
            assert attributes["type"] == "module"


def test_pictures_are_only_shapes():
    for file in SVG:
        text = read(file).replace('xmlns="http://www.w3.org/2000/svg"', "", 1)
        assert not re.search(r"<(script|style|image|use|a|foreignObject|animate|set)\b|\son\w+=|href|http|url\((?!#)|style=|<!|<\?", text), name_of(file)


def test_styles_load_only_our_pictures():
    for file in CSS:
        text = without_comments(read(file))
        assert "@import" not in text and "@font-face" not in text and "expression(" not in text
        for address in re.findall(r"url\(([^)]*)\)", text):
            picture = re.fullmatch(r"'\.\./icons/([a-z-]+\.svg)'", address)
            assert picture and (APP / "icons" / picture[1]).is_file(), address


def values_of(value):
    """The parts of a value, without cutting calc(1px + 2px) apart."""
    return re.findall(r"(?:[^\s(]|\((?:[^()]|\([^()]*\))*\))+", value)


def test_styles_know_no_left_and_right():
    """Arabic and Hebrew run from right to left, so only start and end are used."""
    for file in CSS:
        text = without_comments(read(file))
        assert not re.search(r"\b(left|right|float|clear)\b", text), name_of(file)
        for name, value in re.findall(r"\b(padding|margin|inset|border-width|border-style|border-color):\s*([^;]+);", text):
            values = values_of(value)
            assert len(values) < 4 or values[1] == values[3], f"{name_of(file)}: {name}: {value}"
        for value in re.findall(r"border-radius:\s*([^;]+);", text):
            assert len(values_of(value)) == 1, f"{name_of(file)}: border-radius: {value}"


def test_every_class_is_used():
    script = "\n".join(read(file) for file in JS)
    selectors = "\n".join(re.findall(r"([^{}]+)\{", "\n".join(without_comments(read(file)) for file in CSS)))
    for name in set(re.findall(r"\.(-?[a-zA-Z_][\w-]*)", selectors)):
        if name.startswith("i-"):
            assert re.search(rf"'{name[2:]}'", script), f"The icon {name} is not used."
        else:
            assert re.search(rf"(?<![\w-]){re.escape(name)}(?![\w-])", script), f"The class {name} is not used."


def test_every_picture_is_used():
    styles = "\n".join(read(file) for file in CSS)
    assert {file.name for file in (APP / "icons").glob("*.svg")} == set(re.findall(r"/icons/([a-z-]+\.svg)", styles))
    script = "\n".join([*(read(file) for file in JS), read(APP / "index.html")])
    for file in [*(APP / "art").glob("*.svg"), *APP.glob("*.svg")]:
        # icon.svg is for the desktop app: its window and the installers.
        assert file.stem in script or file.name == "icon.svg", file.name


def test_every_icon_has_a_picture():
    """An icon without a picture would be a black square."""
    icons = set(re.findall(r"\.i-([a-z-]+) \{ --picture", read(APP / "css" / "icons.css")))
    script = "\n".join(read(file) for file in JS)
    asked = set(re.findall(r"(?:\bicon\(|\biconButton\(|\bsign: )'([a-z-]+)'", script))
    assert len(asked) > 20 and asked <= icons, asked - icons


def imports_of(text):
    """(name in this file, name in the other file, path) for everything that a file imports."""
    out = []
    for names, path in re.findall(r"^import \{([^}]*)\} from '([^']+)';", text, re.MULTILINE):
        for entry in filter(None, (part.strip() for part in names.split(","))):
            theirs, _, ours = entry.partition(" as ")
            out.append((ours or theirs, theirs, path))
    return out


def test_imports_fit_and_are_used():
    exported, wanted = {}, set()
    for file in JS:
        names = re.findall(r"^export (?:async )?(?:const|let|function|class) (\w+)", read(file), re.MULTILINE)
        exported[file.resolve()] = set(names)
    for file in JS:
        text = read(file).replace("...", " ")  # or the name would look like a part of something, as in x.name
        for ours, theirs, path in imports_of(text):
            source = (file.parent / path).resolve()
            assert theirs in exported[source], f"{name_of(file)} imports {theirs}, but {path} has no such thing."
            assert len(re.findall(rf"(?<![\w.]){ours}\b", text)) > 1, f"{name_of(file)} does not use {ours}."
            wanted.add((source, theirs))
    left = {(name_of(file), name) for file, names in exported.items() for name in names if (file, name) not in wanted}
    # The tests look at the shapes of the texts with this one.
    assert left <= {("app/lib/text.js", "useLanguage")}


def all_keys():
    return re.findall(r"^  '([a-z][\w.-]*)':", read(APP / "strings" / "en.js"), re.MULTILINE)


def known_keys():
    return set(all_keys())


def test_no_text_takes_the_place_of_another_one():
    keys = all_keys()
    assert sorted({key for key in keys if keys.count(key) > 1}) == [], "These names are in en.js twice. The last one wins."


def test_every_text_is_there_and_used():
    known = known_keys()
    used = set()
    for file in JS:
        if "strings" not in file.parts:
            used |= set(re.findall(r"'([a-z][a-z0-9_-]*(?:\.[a-z0-9_-]+)*)'", read(file)))
    asked = set()
    for file in JS:
        if "strings" not in file.parts:
            asked |= set(re.findall(r"\b(?:t|say|textParts)\(\s*'([^']+)'", read(file)))
    asked |= {key for key in used if "." in key and key not in METHODS and not key.endswith((".js", ".svg", ".css"))}
    assert asked - known == set(), "These texts are missing in en.js."
    assert known - used == set(), "Nobody uses these texts."


@pytest.mark.parametrize("file", [f for f in UI.rglob("*") if f.suffix in {".js", ".css", ".html", ".svg", ".py", ".md", ".txt"}], ids=name_of)
def test_files_are_tidy(file):
    data = file.read_bytes()
    assert not data.startswith(b"\xef\xbb\xbf"), "No byte order mark, please."
    assert b"\r" not in data, "Lines end with LF."
    assert data.endswith(b"\n") and not data.endswith(b"\n\n"), "There is one line end at the end."
    text = data.decode("utf-8")
    assert not re.search(r"[ \t]\n", text), "There are spaces at the end of a line."
    unfinished = ["TO" + "DO", "FIX" + "ME", "X" * 3 + ":"]
    assert not [word for word in unfinished if word in text]


def test_the_pretend_program_is_not_in_the_app():
    names = [file.relative_to(APP).as_posix() for file in APP.rglob("*")]
    assert not [name for name in names if re.search(r"mock|test|\.py$|\.map$", name)]
    assert found_in(JS, r"\bmock\b") == []


def test_no_key_in_the_files():
    """Also invented keys are put together when a test runs, or somebody has to check each time whether they are real."""
    key = "-".join(["AGE", "SECRET", "KEY"])
    for file in UI.rglob("*"):
        if file.suffix in {".js", ".py", ".html", ".md"} and file.name != "test_real_program.py":
            assert not re.search(key + r"-(PQ-)?1[A-Z0-9]{8,}", read(file)), name_of(file)
