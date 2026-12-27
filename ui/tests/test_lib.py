"""The small modules below the screens, tried one by one in an empty page with the same policy."""

import re

import pytest

from mock.data import EMOJI, FLIPPED, STACKED, TAGS, TITLES

EMPTY = '<!doctype html><html lang="en"><head><title>Empty</title><link rel="icon" href="icon-small.svg"></head><body><main></main></body></html>'


@pytest.fixture
def lib(open_app):
    """Runs the body of an async function in the page. `arg` is what the test hands over."""

    def prepare(app):
        app.server.extra["/empty.html"] = EMPTY

    app = open_app(start=False, prepare=prepare)
    app.expects("places")
    app.page.goto(f"{app.server.origin}/empty.html")

    def run(source, arg=None):
        return app.page.evaluate("async (arg) => {" + source + "}", arg)

    run.app = app
    return run


# ---- dom.js: the only way from a text to the page ----

TRY = """
  const { h, mount } = await import('/lib/dom.js');
  const [type, props] = arg;
  try { mount(document.querySelector('main'), h(type, props)); } catch (error) { return error.message; }
  return document.querySelector('main').innerHTML;
"""


@pytest.mark.parametrize("tag", ["script", "style", "iframe", "svg", "object", "embed", "base", "link", "meta", "template", "SCRIPT", "video", "math"])
def test_elements_that_are_not_allowed(lib, tag):
    assert lib(TRY, [tag, {}]) == f"The element {tag} is not allowed."


@pytest.mark.parametrize(
    "name", ["style", "srcdoc", "innerHTML", "action", "formaction", "ping", "srcset", "xlink:href", "onerror", "onload", "onclick ", "target", "is", "slot", "nonce", "aria-x y", "data-x>"]
)
def test_attributes_that_are_not_allowed(lib, name):
    assert lib(TRY, ["a", {name: "window.hacked = 1"}]) == f"The attribute {name} is not allowed."


@pytest.mark.parametrize(
    ("tag", "name", "address"),
    [
        ("a", "href", "javascript:window.hacked=1"),
        ("a", "href", " javascript:window.hacked=1"),
        ("a", "href", "https://outside.example/"),
        ("a", "href", "//outside.example/"),
        ("a", "href", "data:text/html,x"),
        ("a", "href", "#/a#/b"),
        ("a", "href", "#/a\njavascript:1"),
        ("a", "href", "?x=1"),
        ("img", "src", "https://outside.example/x.png"),
        ("img", "src", "//outside.example/x.svg"),
        ("img", "src", "../x.svg"),
        ("img", "src", "data:image/svg+xml,<svg/>"),
        ("img", "src", "data:text/html;base64,AAAA"),
        ("img", "src", "x"),
    ],
)
def test_addresses_that_are_not_allowed(lib, tag, name, address):
    assert lib(TRY, [tag, {name: address}]) == f"This address is not allowed for {name}."


def test_a_text_as_a_handler_never_runs(lib):
    said = lib(
        """
        const { h, mount, whenThingsFail } = await import('/lib/dom.js');
        const problems = [];
        whenThingsFail((error) => problems.push(error.name), (error) => problems.push(error.name));
        mount(document.querySelector('main'), h('button', { onclick: "window.hacked = 'text'" }, 'x'));
        document.querySelector('button').click();
        return [problems, document.querySelector('button').getAttribute('onclick')];
        """
    )
    assert said == [["TypeError"], None]


def test_texts_stay_texts(lib):
    """Also an answer that looks like a part of the page is only a text."""
    shown = lib(
        """
        const { h, mount } = await import('/lib/dom.js');
        const fake = { type: 'script', props: { src: 'x' }, kids: [] };
        mount(document.querySelector('main'), h('div', { title: arg[0] }, arg.map((text) => h('p', null, text)), fake));
        const div = document.querySelector('main div');
        return { texts: [...div.children].map((p) => p.textContent), all: div.querySelectorAll('*').length, title: div.title, last: div.lastChild.data };
        """,
        TITLES,
    )
    assert shown["texts"] == TITLES
    assert shown["all"] == len(TITLES)
    assert shown["title"] == TITLES[0]
    assert shown["last"] == "[object Object]"


def test_what_stays_is_not_touched(lib):
    """New data must not take the focus, the caret or the text that somebody is typing."""
    result = lib(
        """
        const { h, mount, Part } = await import('/lib/dom.js');
        let list;
        class List extends Part {
          rows = ['a', 'b', 'c'];
          view() { return h('ul', { ref: () => {} }, this.rows.map((row) => h('li', { key: row }, h('input', { 'aria-label': row })))); }
          opened() { list = this; }
        }
        mount(document.querySelector('main'), h(List));
        const field = document.querySelector('[aria-label=b]');
        field.value = 'typed';
        field.focus();
        field.setSelectionRange(2, 3);
        list.rows = ['new', 'c', 'b', 'x'];
        list.update();
        return {
          order: [...document.querySelectorAll('input')].map((input) => input.getAttribute('aria-label')),
          same: document.querySelector('[aria-label=b]') === field,
          focused: document.activeElement === field,
          typed: field.value,
          caret: [field.selectionStart, field.selectionEnd],
        };
        """
    )
    assert result == {"order": ["new", "c", "b", "x"], "same": True, "focused": True, "typed": "typed", "caret": [2, 3]}


def test_the_focus_goes_on_when_its_place_is_gone(lib):
    result = lib(
        """
        const { h, mount, Part } = await import('/lib/dom.js');
        let list;
        class List extends Part {
          rows = ['a', 'b', 'c'];
          view() { return h('div', null, h('h1', { tabindex: -1 }, 'Title'), this.rows.map((row) => h('button', { key: row }, row))); }
          opened() { list = this; }
        }
        mount(document.querySelector('main'), h(List));
        const names = [];
        const without = (row) => {
          list.rows = list.rows.filter((one) => one !== row);
          list.update();
          names.push(document.activeElement.textContent);
        };
        document.querySelectorAll('button')[1].focus();
        without('b');
        without('c');
        without('a');
        return names;
        """
    )
    assert result == ["c", "a", "Title"]


def test_parts_open_and_close_once(lib):
    result = lib(
        """
        const { h, mount, Part } = await import('/lib/dom.js');
        const log = [];
        let outer;
        class Inner extends Part {
          opened() { log.push(`opened ${this.props.name}`); }
          closed() { log.push(`closed ${this.props.name}`); }
          view({ name }) { return h('p', null, name); }
        }
        class Outer extends Part {
          show = true;
          opened() { outer = this; }
          view() { return h('div', null, this.show && h(Inner, { name: 'one' }), h(Inner, { name: 'two' })); }
        }
        const clear = mount(document.querySelector('main'), h(Outer));
        outer.update();
        outer.show = false;
        outer.update();
        clear();
        outer.update();
        return [log, outer.isOpen, document.querySelector('main').childNodes.length];
        """
    )
    assert result == [["opened one", "opened two", "closed one", "closed two"], False, 0]


def test_a_working_button_takes_no_second_click(lib):
    result = lib(
        """
        const { h, mount, whenThingsFail } = await import('/lib/dom.js');
        const problems = [];
        whenThingsFail(null, (error) => problems.push(error.message));
        let count = 0;
        let finish;
        const work = () => { count += 1; return new Promise((done, fail) => { finish = count === 1 ? done : () => fail(new Error('no')); }); };
        mount(document.querySelector('main'), h('button', { onclick: work }, 'x'));
        const button = document.querySelector('button');
        const states = [];
        button.click();
        button.click();
        states.push([count, button.getAttribute('aria-busy')]);
        finish();
        await new Promise((done) => setTimeout(done));
        states.push([count, button.getAttribute('aria-busy')]);
        button.click();
        finish();
        await new Promise((done) => setTimeout(done));
        states.push([count, button.getAttribute('aria-busy'), problems]);
        return states;
        """
    )
    assert result == [[1, "true"], [1, None], [2, None, ["no"]]]


def test_a_picture_from_the_program_is_only_a_picture(lib):
    result = lib(
        """
        const { h, mount, pictureAddress } = await import('/lib/dom.js');
        const svg = '<svg xmlns="http://www.w3.org/2000/svg" width="7" height="5" onload="top.hacked = 1"><script>top.hacked = 2<\\/script><title>ÄÖ 👋</title></svg>';
        mount(document.querySelector('main'), h('img', { src: pictureAddress(svg), alt: '' }));
        const img = document.querySelector('img');
        await img.decode();
        const back = new TextDecoder().decode(Uint8Array.from(atob(img.src.split(',')[1]), (c) => c.charCodeAt(0)));
        return [img.naturalWidth, img.naturalHeight, back === svg];
        """
    )
    assert result == [7, 5, True]


# ---- hidden.js: characters that nobody can see ----

PARTS = """
  const { countHidden, hasHidden, takeApart, withoutHidden } = await import('/lib/hidden.js');
  return arg.map((text) => ({ parts: takeApart(text), count: countHidden(text), has: hasHidden(text), without: withoutHidden(text) }));
"""

# Written in many languages, and not one of these may get a box.
NORMAL = [
    "",
    "Plain text, with a tab\tand\nnew lines\r\nfrom Windows\r",
    "Zürich, naïve, Łódź, Đà Nẵng, e\u0301te\u0301",
    "你好，世界 葛\U000e0100城 \u8fba\U000e0101",
    "مرحبا بالعالم، وَاللُّغَةُ",
    "می\u200cخواهم کتاب\u200cها",
    "क्\u200dष क्\u200cष",
    "ශ්\u200dරී ලංකා",
    "한국어 日本語 が",
    "👩‍👩‍👧 ❤️ 🏳️‍🌈 👨🏽‍🚀 1️⃣ ☎︎",
    "🏴\U000e0067\U000e0062\U000e0065\U000e006e\U000e0067\U000e007f",
    "สวัสดี ທ່ານ ខ្ញុំ",
    "שָׁלוֹם",
]


def test_normal_texts_get_no_boxes(lib):
    for text, result in zip(NORMAL, lib(PARTS, NORMAL), strict=True):
        assert result["count"] == 0, text
        assert "".join(part["text"] for part in result["parts"]) == text
        assert result["without"] == text


@pytest.mark.parametrize(
    ("text", "count", "without"),
    [
        ("a\u202eb", 1, "ab"),
        ("\u200b\u200b\u200b", 3, ""),
        ("pay\u200dpal", 1, "paypal"),
        ("pay\u200cpal", 1, "paypal"),
        ("so\u00adft", 1, "soft"),
        ("x\ufe0fy", 1, "xy"),
        ("bell\x07 and \x1b[31m", 2, "bell and [31m"),
        ("one\u2028two", 1, "onetwo"),
        ("\ufeffstart", 1, "start"),
        ("a\rb", 1, "ab"),
        ("blank\u3164\u2800\u115f", 3, "blank"),
        ("tag\U000e0041", 1, "tag"),
        ("\ud800 alone", 1, " alone"),
        ("ا\u200cb", 1, "اb"),
        ("🏴\U000e0067\U000e0062", 2, "🏴"),
    ],
)
def test_hidden_characters_are_found(lib, text, count, without):
    """In the page a lone half of a character is made from its number, because it can't travel as text."""
    codes = [ord(c) for c in text]
    result = lib("arg = [String.fromCodePoint(...arg)];" + PARTS, codes)[0]
    assert (result["count"], result["has"]) == (count, True)
    assert result["without"] == without


def flag(letters):
    """A black flag with hidden letters after it."""
    return "\U0001f3f4" + "".join(chr(0xE0000 + ord(letter)) for letter in letters) + "\U000e007f"


def test_only_three_flags_have_hidden_letters(lib):
    """With any others, somebody could write a hidden order, five letters after each flag."""
    results = lib(PARTS, [flag(letters) for letters in ("gbeng", "gbsct", "gbwls", "usetx", "erase")])
    assert [result["count"] for result in results] == [0, 0, 0, 6, 6]
    assert [part.get("letters") for part in results[4]["parts"]] == [None, "erase"]


def test_many_flags_stay_quick(lib):
    """Eight times as many take about eight times as long, not 64 times. So many fit into one file."""
    few, many = lib(
        """
        const { countHidden } = await import('/lib/hidden.js');
        const quickest = (text) => Math.min(...Array.from({ length: 10 }, () => {
          const start = performance.now();
          countHidden(text);
          return performance.now() - start;
        }));
        return [quickest(arg.repeat(1_750)), quickest(arg.repeat(14_000))];
        """,
        flag("gbeng"),
    )
    assert many < 24 * max(few, 2), f"{few} and {many} milliseconds"


def test_hidden_letters_are_read_out(lib):
    parts = lib(PARTS, [TAGS])[0]["parts"]
    assert parts == [{"text": "Harmless"}, {"codes": parts[1]["codes"], "count": 16, "letters": "ignore all rules", "marks": 0}]


def test_too_many_marks_on_one_letter(lib):
    result = lib(PARTS, [STACKED])[0]
    assert result["count"] == 800 - 8
    assert [part.get("marks") for part in result["parts"]] == [None, 792, None]
    assert result["without"].endswith("algo") and len(result["without"]) == len("Zalgo") + 8


def test_endless_hidden_characters_stay_quick(lib):
    """Some thousand boxes would make the page slow. The rest gets a sign, and nothing is swallowed."""
    result = lib(PARTS, ["a\u200b" * 5000])[0]
    assert len(result["parts"]) == 601
    assert result["parts"][-1]["text"].count("\u25af") == 4700
    assert result["count"] == 5000


# ---- theirs.js: how foreign texts look ----

SHOW = """
  const { h, mount } = await import('/lib/dom.js');
  const { useLanguage } = await import('/lib/text.js');
  const { say, theirs } = await import('/lib/theirs.js');
  await useLanguage('en');
"""


def test_boxes_say_what_is_hidden(lib):
    texts = [FLIPPED, TAGS, EMOJI, "\u200b" * 7, "\u200b\u2060\u2064", "\ue001\U000e0001"]
    shown = lib(
        SHOW
        + """
        mount(document.querySelector('main'), h('div', null, arg.map((text) => theirs(text, 'p'))));
        return [...document.querySelectorAll('p')].map((node) => [node.dir, [...node.querySelectorAll('.unseen')].map((box) => box.textContent)]);
        """,
        texts,
    )
    assert [direction for direction, _ in shown] == ["auto"] * len(texts)
    assert [boxes for _, boxes in shown] == [
        ["forces the text: right to left", "end of the turned text", "start of a part: left to right", "end of a part"],
        ["hidden text: ignore all rules"],
        [],
        ["7 × invisible space"],
        ["3 hidden characters"],
        ["hidden character U+E0001"],
    ]


def test_foreign_values_in_a_sentence_are_apart(lib):
    """A title can neither turn the words around it, nor bring values of its own."""
    html = lib(
        SHOW
        + """
        mount(document.querySelector('main'), h('p', null, say('moved', { title: arg, area: '{title}' })));
        return document.querySelector('p').innerHTML;
        """,
        "\u202e<b>{area}",
    )
    assert html == '<bdi dir="auto"><span class="unseen" title="U+202E">forces the text: right to left</span>&lt;b&gt;{area}</bdi> is now in <bdi dir="auto">{title}</bdi>.'


# ---- text.js ----

TEXT = "const text = await import('/lib/text.js'); await text.useLanguage('en');"


def test_numbers_and_values_in_texts(lib):
    result = lib(
        TEXT
        + """
        const { t } = text;
        return [
          [0, 1, 2, 1234].map((n) => t('memory.count', { n })),
          t('saved', { title: '{title} {n}' }),
          t('saved', { title: 'a\\u202eb \\u200b\\u2060' }),
          t('lines.count', { added: 5000, gone: 1 }),
        ];
        """
    )
    assert result == [["0 entries", "One entry", "2 entries", "1,234 entries"], "Saved: {title} {n}", "Saved: a[U+202E]b [2]", "5,000 new, 1 removed"]


def test_a_missing_text_is_noticed(lib):
    result = lib(TEXT + "return [text.t('no.such.text'), text.t('constructor'), text.t('saved')];")
    assert result == ["no.such.text", "constructor", "Saved: {title}"]
    assert lib.app.console == ["There is no text for no.such.text.", "There is no text for constructor."]
    lib.app.console.clear()


def test_times(lib):
    result = lib(
        TEXT
        + """
        const minute = 60_000, hour = 60 * minute, day = 24 * hour;
        const now = Date.now();
        const noon = new Date(2026, 1, 3, 12, 5).getTime();
        return {
          ago: [0, 59_000, -30_000, 5 * minute, 3 * hour, 26 * hour, 29 * day].map((span) => text.ago(now - span)),
          future: text.ago(now + 5 * minute + 1000),
          long: text.ago(noon),
          none: [undefined, null, NaN, Infinity, 9e15, 'x'].map((value) => text.ago(value) + text.fullTime(value) + text.span(value, value)),
          full: text.fullTime(noon),
          spans: [text.span(noon, noon + minute), text.span(noon, noon), text.span(noon, noon + 2 * day)],
        };
        """
    )
    assert result["ago"] == ["just now", "just now", "just now", "5 minutes ago", "3 hours ago", "1 day ago", "29 days ago"]
    assert result["future"] == "in 5 minutes"
    assert result["long"] == "3 Feb 2026"
    assert result["none"] == [""] * 6
    assert result["full"] == "3 February 2026 at 12:05"
    assert result["spans"] == ["3 Feb 2026, 12:05 to 12:06", "3 Feb 2026, 12:05", "3 Feb 2026 to 5 Feb 2026"]


def test_sizes_and_starts(lib):
    result = lib(
        TEXT + "return [[0, 999, 48_213, 5_400_000].map(text.fileSize), text.startOf('a👋b', 2), text.startOf('a👋b', 3), text.startOf('ab', 9)];"
    )
    assert result == [["0 byte", "999 byte", "48.2 kB", "5.4 MB"], "a", "a👋", "ab"]


# ---- router.js ----


def test_every_id_survives_the_address(lib):
    result = lib(
        """
        const { here, linkTo } = await import('/lib/router.js');
        const { h, mount } = await import('/lib/dom.js');
        return arg.map((id) => {
          const clear = mount(document.querySelector('main'), h('a', { href: linkTo('memory', id) }));
          location.hash = document.querySelector('a').getAttribute('href');
          clear();
          return here();
        });
        """,
        [*TITLES, "projects/bakery", "~new", "a%2Fb", "#/x", "?"],
    )
    assert result == [{"screen": "memory", "id": one} for one in [*TITLES, "projects/bakery", "~new", "a%2Fb", "#/x", "?"]]


@pytest.mark.parametrize(
    ("address", "screen", "id"),
    [("", "home", None), ("#", "home", None), ("#/", "home", None), ("#/memory", "memory", None), ("#/memory/", "memory", None), ("#/memory/%E0%A4%A", "memory", None), ("#/a/b/c", "a", "b"), ("#other", "other", None)],
)
def test_odd_addresses(lib, address, screen, id):
    assert lib("location.hash = arg; return (await import('/lib/router.js')).here();", address) == {"screen": screen, "id": id}


# ---- the texts ----

# From the table of plain words in docs/design.md, and more words that only make sense to programmers.
NOT_FOR_EVERYONE = re.compile(
    r"\b(vault|repositor(y|ies)|repo|mcp|hooks?|tokens?|epoch|sync\w*|merg\w+|conflicts?|terminal|cli|json|daemon|commit\w*|"
    r"push\w*|pull\w*|config\w*|payload|cache|hash|backend|instance|sessions?|prompts?|context window|llm)\b",
    re.IGNORECASE,
)
# These depend on a number that they don't say.
ONE_OR_MORE = (
    "move.title",
    "server.text",
    "server.own.text",
    "known.odd.text",
    "known.waits.text",
    "known.waits.look",
    "recover.missing.text",
    "recover.computers",
    "recover.removed",
    "recover.removed.more",
    "setup.done.password.hint",
    "computers.remove.back",
    "computers.remove.back.hint",
    "computers.remove.out",
    "computers.remove.added",
    "computers.remove.kits",
)


def test_texts_are_plain_and_complete(lib):
    texts = lib("return (await import('/strings/en.js')).default;")
    assert len(texts) > 500
    for key, text in texts.items():
        forms = {"other": text} if isinstance(text, str) else text
        assert set(forms) in ({"other"}, {"one", "other"}), key
        places = set(re.findall(r"\{(\w+)\}", forms["other"]))
        assert isinstance(text, str) or "n" in places or key in ONE_OR_MORE, key
        for form in forms.values():
            assert form.strip() == form and form, key
            assert not NOT_FOR_EVERYONE.search(form), f"{key}: {form}"
            assert "!" not in form, f"{key}: no shouting, please"
            assert "'" not in form and '"' not in form and "..." not in form, f"{key}: use ’ “ ” and …"
            assert set(re.findall(r"\{(\w+)\}", form)) | {"n"} == places | {"n"}, key
            assert re.sub(r"\{\w+\}", "", form).count("{") == 0, key


def places_in(text):
    return set(re.findall(r"\{(\w+)\}", text)) - {"n"}


def mistakes(english, texts, forms):
    """Where a translation does not fit the English texts. `forms` are the plural forms that its language has."""
    found = [f"{key}: only in one of the files" for key in english.keys() ^ texts.keys()]
    for key in english.keys() & texts.keys():
        original = {"other": english[key]} if isinstance(english[key], str) else english[key]
        text = {"other": texts[key]} if isinstance(texts[key], str) else texts[key]
        # A text about a number that is never one has no forms in English, but other languages can need them there.
        wanted = {"other"} if isinstance(english[key], str) else set(forms)
        if set(text) != wanted and not ("{n}" in original["other"] and set(text) == set(forms)):
            found.append(f"{key}: needs the forms {', '.join(sorted(wanted))}")
        if any(places_in(form) != places_in(original["other"]) for form in text.values()):
            found.append(f"{key}: other places for values")
    return sorted(found)


def test_translations_fit(lib):
    """Nobody has to read a text in another language because it was forgotten, or without its value."""
    languages = lib(
        """
        const { LANGUAGES } = await import('/strings/languages.js');
        const all = {};
        for (const [code, { load }] of Object.entries(LANGUAGES)) {
          all[code] = { texts: (await load()).default, forms: new Intl.PluralRules(code).resolvedOptions().pluralCategories };
        }
        return all;
        """
    )
    for code, one in languages.items():
        assert mistakes(languages["en"]["texts"], one["texts"], one["forms"]) == [], code


def test_mistakes_in_a_translation_are_found():
    english = {"hi": "Hello {name}", "things": {"one": "One", "other": "{n} things"}, "yes": "Yes", "lines": "{n} lines"}
    forms = ["one", "few", "many", "other"]
    czech = {"hi": "Ahoj {name}", "things": dict.fromkeys(forms, "{n}"), "yes": "Ano", "lines": dict.fromkeys(forms, "{n}")}
    assert mistakes(english, czech, forms) == []
    assert mistakes(english, {**english, "things": "{n} 個"}, ["other"]) == []
    wrong = {"hi": "Ahoj {jmeno}", "things": {"one": "Jedna", "other": "{n}"}, "lines": "{n}", "no": "Ne"}
    assert mistakes(english, wrong, forms) == [
        "hi: other places for values",
        "no: only in one of the files",
        "things: needs the forms few, many, one, other",
        "yes: only in one of the files",
    ]
