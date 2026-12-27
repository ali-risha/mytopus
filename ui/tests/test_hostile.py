"""Names, texts, files and pictures that attack the page. Nothing of it may run, leave its place, or hide something.

`App.check()` looks after every test whether something ran, left the computer, or broke a rule of the page.
"""

import re
from urllib.parse import quote

import pytest
from playwright.sync_api import expect

from mock.data import ARABIC, FLIPPED, LONG_WORD, PICTURE, SCRIPT, SLOTS, TAGS, TITLES
from window import App

SCREENS = ["home", "memory", "waiting", "tasks", "chats", "agents", "areas", "computers", "settings"]
CODE = "0123456789ABCDEFGHJKMNPQR"


@pytest.fixture(scope="module")
def shared(browser):
    app = App(browser, "hostile")
    yield app
    try:
        app.check()
    finally:
        app.close()


@pytest.fixture
def hostile(shared):
    """The app full of hostile things, on its first page in a normal window."""
    shared.page.set_viewport_size({"width": 1280, "height": 800})
    shared.page.evaluate("document.documentElement.dir = 'ltr'")
    if shared.dialog.count():
        shared.press("Escape")
    shared.go("#/")
    yield shared
    assert shared.page.evaluate("window.hacked ?? null") is None


def look_closely(app, address):
    """Open an address and look at it in a wide and a narrow window, and in the other direction."""
    app.go(address)
    app.settle()
    for width in (1280, 380):
        app.page.set_viewport_size({"width": width, "height": 800})
        app.is_tidy()
    app.page.evaluate("document.documentElement.dir = 'rtl'")
    app.is_tidy()
    app.page.evaluate("document.documentElement.dir = 'ltr'")
    app.page.set_viewport_size({"width": 1280, "height": 800})


@pytest.mark.parametrize("name", SCREENS)
def test_every_screen(hostile, name):
    look_closely(hostile, f"#/{name}")


def test_every_entry(hostile):
    ids = list(hostile.program.items)[: len(TITLES)]
    for one, title in zip(ids, TITLES, strict=True):
        look_closely(hostile, f"#/memory/{one}")
        expect(hostile.page.locator(".detail h2")).to_be_visible()
    hostile.click("Edit")
    hostile.settle()
    hostile.is_tidy()


def test_everything_that_waits(hostile):
    ids = [i for i, one in hostile.program.items.items() if one["choice"] or any(v["waiting"] for v in one["versions"])]
    assert len(ids) > len(TITLES)
    for one in ids:
        look_closely(hostile, f"#/waiting/{one}")
        expect(hostile.page.locator(".detail h2")).to_be_visible()


@pytest.mark.parametrize("name", ["chats", "areas"])
def test_every_page(hostile, name):
    ids = list(hostile.program.chats) if name == "chats" else [area["id"] for area in hostile.program.areas]
    for one in ids:
        look_closely(hostile, f"#/{name}/{quote(one, safe='')}")


def test_every_agent(hostile):
    for n in range(4):
        hostile.go(f"#/agents/agent-{n}")
        hostile.settle()
        for change in hostile.page.locator(".plan summary").all():
            change.click()
        look_closely(hostile, f"#/agents/agent-{n}")
    hostile.go("#/agents/agent-0")
    hostile.click("Look for it")
    hostile.sees("entries stay where they are")
    hostile.is_tidy()
    # The names of plugins and folders of projects are not ours either.
    hostile.go("#/agents/agent-2")
    hostile.click("Look for it")
    hostile.sees("From the plugin", "Only for work in the folder")
    look_closely(hostile, "#/agents/agent-2")


def test_agents_with_a_hostile_folder(hostile):
    for n in range(len(TITLES)):
        look_closely(hostile, f"#/agents/custom-{n}")
        expect(hostile.page.locator("h1").filter(visible=True).first).to_be_visible()


def test_dialogs(hostile):
    hostile.go(f"#/memory/{next(iter(hostile.program.items))}")
    hostile.fold("More").click()
    hostile.click("Erase for good")
    expect(hostile.dialog).to_contain_text(SCRIPT)
    hostile.is_tidy()
    hostile.dialog.get_by_role("button", name="Erase for good").click()
    hostile.sees("These agents still have a copy of their own.")
    hostile.is_tidy()
    hostile.press("Escape")
    hostile.go("#/chats")
    hostile.page.locator(".rows a").first.click()
    hostile.click("Continue in another agent")
    hostile.sees("Copy this text and paste it into any agent.")
    hostile.is_tidy()
    hostile.press("Escape")
    hostile.go("#/computers")
    hostile.go("#/computers/computer-1")
    hostile.is_tidy()
    hostile.tick("I don’t know this computer")
    hostile.click("Next")
    hostile.click("That is done, go on")
    hostile.page.get_by_role("checkbox").first.check()
    hostile.sees("These computers are then out too:")
    hostile.is_tidy()
    hostile.tick("No, go on without it")
    hostile.click("Remove it")
    hostile.sees("Your other passwords.")
    hostile.is_tidy()


def test_adding_a_computer_with_a_hostile_name(hostile):
    hostile.go("#/computers/add")
    hostile.click("Show the code")
    hostile.title("Code for the other computer")
    expect(hostile.page.locator("img.qr")).to_be_visible()
    hostile.is_tidy()
    hostile.title("Do both computers show the same number?")
    hostile.misses(PICTURE)
    hostile.click("Yes, let it in")
    hostile.news(f"{PICTURE} is added.")
    hostile.title("Computers and recovery")
    hostile.is_tidy()


def test_a_hostile_kit(hostile):
    """The picture of the key is only a picture: a script in it does not run, and it loads nothing."""
    hostile.go("#/computers/kit")
    hostile.click("Show my new kit")
    picture = hostile.page.locator("img.qr")
    expect(picture).to_be_visible()
    assert picture.get_attribute("src").startswith("data:image/svg+xml")
    hostile.is_tidy()


def test_a_hostile_server(hostile):
    hostile.go("#/settings")
    hostile.click("Choose another place")
    hostile.fold("My own server").click()
    hostile.tick("Server with SSH")
    for label, value in [("Server", PICTURE), ("User name", SCRIPT), ("Folder on the server", SCRIPT)]:
        hostile.field(label).fill(value)
    hostile.click("Use this place")
    hostile.sees("Is this your server?")
    hostile.is_tidy()
    hostile.press("Escape")


def test_set_up_with_hostile_names(open_app):
    app = open_app("hostile-new")
    app.is_tidy()
    app.button("Start new", exact=False).click()
    app.click("Next")
    app.title("Where should your copy be?")
    app.is_tidy()
    app.tick("Only on this computer")
    app.click("Next")
    app.title("Your recovery kit")
    app.is_tidy()
    app.click("I have saved it")
    expect(app.page.get_by_text(PICTURE)).to_be_visible()  # what the program asks is hostile too
    app.field(PICTURE).fill(app.program.next_key[-6:])
    app.click("Check")
    app.title("Which agents should share the memory?")
    app.settle()
    app.is_tidy()
    app.button("Connect", exact=False).last.click()
    app.title("What your agents already know")
    app.settle()
    app.is_tidy()
    app.button("Bring in", exact=False).last.click()
    app.title("Your shared memory is ready")
    app.is_tidy()
    app.click("Open Mytopus")
    app.page.locator(".weather").first.wait_for()


@pytest.mark.parametrize("phase", ["removed", "contested"])
def test_a_removed_computer_with_hostile_agents(open_app, phase):
    def prepare(app):
        app.program.phase = phase
        for one in app.program.agents:
            one["problem"] = {"code": "agent_file", "message": f"{PICTURE} is not as expected.", "hint": SCRIPT}

    app = open_app("hostile", prepare=prepare)
    app.sees(f"{PICTURE} removed it on")
    app.is_tidy()
    app.click("That was not me" if phase == "removed" else "Decide here")
    app.click("That is done, go on")
    app.is_tidy()
    app.click("Start a new brain with everything in it")
    app.click("Next")
    app.is_tidy()
    app.click("Back")
    app.click("Back")
    app.click("Take Mytopus out of my agents")
    app.click("Take it out")
    expect(app.page.get_by_role("alert").first).to_contain_text(SCRIPT)
    app.is_tidy()


def test_join_with_hostile_names(open_app):
    app = open_app("hostile-new")
    app.button("Add this computer", exact=False).click()
    app.click("Next")
    app.title("Where is your copy?")
    app.click("Next")
    app.title("Type in the code")
    app.field("Code from the other computer").fill(CODE)
    app.click("Next")
    app.title("Do both computers show the same number?")
    app.click("Yes, the same number")
    app.title("Which agents should share the memory?")


def test_recover_with_hostile_names(open_app):
    app = open_app("hostile-new")
    app.button("Use my recovery kit", exact=False).click()
    app.click("Next")
    app.title("Where is your copy?")
    app.click("Next")
    app.title("Type in your recovery key")
    app.field("Recovery key").fill(app.program.key)
    app.click("Next")
    app.title("Not everything is here yet")
    app.is_tidy()
    app.click("Look again")
    app.title("Which of these computers do you still have?")
    app.click("Next")
    app.is_tidy()
    for one in app.page.get_by_label("It is gone, or I don’t know it").all():
        one.check()
    app.click("Next")
    app.title("Which agents should share the memory?")
    assert app.asked("setup.recover")["remove"] == TITLES
    app.settle()
    app.is_tidy()


# ---- a lot of it ----


def test_ten_thousand_lines(hostile):
    hostile.go(f"#/memory/{hostile.item('Ten thousand lines')}")
    hostile.sees("9,800 more lines are not shown.")
    lines = hostile.page.locator(".detail .lines li")
    expect(lines).to_have_count(200)
    hostile.click("Show 1,000 more")
    expect(lines).to_have_count(1200)
    hostile.click("Show all")
    expect(lines).to_have_count(10_000)
    expect(lines.last).to_have_text("Line 10000 of a very long text.")
    hostile.is_tidy()


def test_one_very_long_line(hostile):
    hostile.go(f"#/memory/{hostile.item('One long line')}")
    line = hostile.page.locator(".detail .lines .line")
    expect(line).to_have_text("x" * 2000)
    hostile.click("Show 298,000 more characters")
    hostile.until("document.querySelector('.detail .lines .line').textContent.length === 300000")
    hostile.is_tidy()


def test_two_thousand_entries(hostile):
    hostile.go("#/memory")
    rows = hostile.page.locator(".rows .row")
    expect(rows).to_have_count(60)
    hostile.page.get_by_role("searchbox").fill("item number 19")
    hostile.sees(f"{sum('19' in str(n) for n in range(60, 2000))} entries found")
    hostile.page.get_by_role("searchbox").fill("")
    expect(rows).to_have_count(60)


# ---- it looks like what it is ----


def shown_title(app, title):
    app.go(f"#/memory/{app.item(title)}")
    heading = app.page.locator(".detail h2")
    expect(heading).to_be_visible()
    return heading


def test_code_is_shown_as_text(hostile):
    for title in (SCRIPT, PICTURE, SLOTS):
        expect(shown_title(hostile, title)).to_have_text(title)


def test_hidden_characters_have_a_name(hostile):
    expect(shown_title(hostile, FLIPPED).locator(".unseen")).to_have_text(
        ["forces the text: right to left", "end of the turned text", "start of a part: left to right", "end of a part"]
    )
    expect(shown_title(hostile, TAGS)).to_contain_text("hidden text: ignore all rules")
    hostile.go("#/")
    hostile.go("#/memory")
    row = hostile.page.locator(".rows .row").filter(has_text="invoice").first
    expect(row.locator(".unseen").first).to_have_text("forces the text: right to left")


def test_each_text_has_its_own_direction(hostile):
    heading = shown_title(hostile, ARABIC)
    direction = "node => getComputedStyle(node.querySelector('[dir=auto]') ?? node).direction"
    assert heading.evaluate(direction) == "rtl"
    assert shown_title(hostile, LONG_WORD).evaluate(direction) == "ltr"


@pytest.mark.parametrize(
    "address",
    ["#/__proto__", "#/constructor", "#/memory/__proto__", "#/agents/constructor", "#/areas/__proto__", "#/chats/toString"]
    + ["#/memory/%E0%A4%A", "#/%", "#//", "#/memory/a/b/c", "#javascript:alert(1)", f"#/memory/{quote(PICTURE)}", f"#/{SCRIPT}", "#/settings/" + "x" * 9000],
)
def test_hostile_addresses(open_app, address):
    app = open_app("friendly")
    app.expects("items.get", "chats.get")
    app.go(address)
    app.settle()
    expect(app.page.locator("h1").filter(visible=True).first).not_to_have_text("This page has stopped working")
    app.is_tidy()
    app.go("#/tasks")
    app.title("Tasks")


# ---- the rules of the page ----


def test_the_page_never_makes_html_from_text(browser):
    """This rule of the browser stops every way to make a page from a text, for example innerHTML."""
    app = App(browser, "hostile", start=False)
    app.server.policy += "; require-trusted-types-for 'script'; trusted-types 'none'"
    app.start()
    for name in SCREENS:
        app.go(f"#/{name}")
        app.settle()
        link = app.page.locator(".rows a, .card.opens a").first
        if link.count():
            link.click()
            app.settle()
    app.check()
    app.close()


def test_the_rules_of_the_real_program(browser):
    """In the browser, the real program allows a little less than the desktop app needs."""
    app = App(browser, "friendly", start=False)
    app.server.policy = re.sub(r"connect-src [^;]+", "connect-src 'self'", app.server.policy)
    app.start()
    app.title("4 things wait for your OK")
    app.click("Undo: Short answers")
    app.news("Undone: Short answers")
    app.check()
    app.close()


def test_the_test_notices_an_attack(browser):
    """If a script could run, check() would see it."""
    app = App(browser, "friendly")
    app.page.evaluate("document.querySelector('h1').innerHTML = '<img src=x onerror=\"window.hacked = 1\">'")
    app.until("performance.now() > 0")
    app.settle()
    with pytest.raises(AssertionError):
        app.check()
    with pytest.raises(AssertionError):
        app.is_tidy()
    app.close()
