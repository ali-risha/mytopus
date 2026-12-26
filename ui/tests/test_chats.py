"""Chats: search, read, go on in another agent, move, erase, bring in older ones."""

import re

import pytest
from playwright.sync_api import expect

HOURS = "Opening hours on the contact page"
MENU = "Texts for the winter menu"
ORDERS = "Order form until 18:00"
SHOPPING = "Shopping list for the weekend"


@pytest.fixture
def chats(open_app):
    app = open_app(path="#/chats")
    app.title("Chats")
    return app


def rows(app):
    return app.page.locator(".rows .row")


def detail(app):
    return app.page.locator(".detail")


def open_chat(app, title):
    app.link(title).click()
    expect(detail(app).get_by_role("heading", level=2)).to_have_text(title)


def test_list_and_read(chats):
    chats.sees("4 chats", "Choose a chat from the list to read it.")
    expect(rows(chats).locator("a")).to_have_text([HOURS, MENU, ORDERS, SHOPPING])
    open_chat(chats, HOURS)
    messages = chats.page.locator(".message")
    expect(messages).to_have_count(6)
    expect(messages.nth(0)).to_contain_text("You")
    expect(messages.nth(1)).to_contain_text("Codex")
    expect(messages.nth(1)).to_contain_text("I'll look them up first.")
    # What a tool gave back is folded away.
    expect(messages.nth(2).get_by_text("Opening hours: Monday to Friday")).to_have_count(0)
    chats.fold("Look up memory").click()
    chats.sees("Opening hours: Monday to Friday, 7:00 to 18:00. Saturday, 8:00 to 12:00.")
    expect(detail(chats)).to_contain_text("On Laptop")
    expect(detail(chats)).to_contain_text("C:\\Users\\sam\\code\\bakery")


def test_a_chat_without_times(chats):
    expect(rows(chats).nth(3).locator("time")).to_have_count(0)
    open_chat(chats, SHOPPING)
    chats.sees("Flour, butter and two kilos of apples.")
    expect(detail(chats).locator("time")).to_have_count(0)
    chats.misses("1970", "Invalid Date", "null", "NaN")


@pytest.mark.parametrize("missing", ["started", "ended"])
def test_a_chat_with_one_time(open_app, missing):
    def prepare(app):
        next(iter(app.program.chats.values()))[missing] = None

    app = open_app(path="#/chats", prepare=prepare)
    open_chat(app, HOURS)
    app.misses("1970", "Invalid Date", "null", "NaN")


def test_only_a_summary(chats):
    open_chat(chats, MENU)
    chats.sees("Only a summary of this chat is kept.", "It has the title, your first message and the last answer.")


def test_search(chats):
    chats.page.get_by_role("searchbox", name="Search your chats").fill("MEMORY")
    chats.sees("One chat found")
    expect(rows(chats).locator("mark")).to_have_text(["memory"])
    chats.field("Agent").select_option(label="Hermes")
    chats.sees("Nothing found")
    chats.click("Show everything")
    chats.sees("4 chats")
    chats.field("Agent").select_option(label="Hermes")
    chats.sees("One chat found")
    assert chats.program.called("chats.list")[-1] == {"agent": "hermes", "offset": 0, "limit": 40}
    chats.field("Agent").select_option(label="All agents")
    chats.field("Area").select_option(label="Bakery website")
    chats.sees("2 chats found")
    # The signs of a search pattern are only letters here.
    chats.page.get_by_role("searchbox").fill("(.*")
    chats.sees("Nothing found")


WITHOUT_CLIPBOARD = "Object.defineProperty(navigator, 'clipboard', { value: undefined })"


@pytest.mark.parametrize("script", ["", WITHOUT_CLIPBOARD])
def test_go_on_in_another_agent(open_app, script):
    """Not every browser lets a page write into the clipboard. Then the text is copied like by hand."""

    def prepare(app):
        app.context.grant_permissions(["clipboard-read", "clipboard-write"], origin=app.server.origin)
        app.page.add_init_script(script)

    chats = open_app(path="#/chats", prepare=prepare)
    open_chat(chats, HOURS)
    chats.click("Continue in another agent")
    chats.sees("Copy this text and paste it into any agent. It can go on from there.")
    text = "\n".join(line.strip("\n") for line in chats.field("The text to copy").locator(".line").all_inner_texts())
    assert text.startswith('Go on with the chat "Opening hours on the contact page" that I had with Codex.')
    chats.dialog.get_by_role("button", name="Copy").click()
    chats.news("Copied")

    other = chats.context.new_page()
    chats.expects("refused")  # this page has no icon, and the browser asks for one
    other.goto(f"{chats.server.origin}/icon-small.svg")
    copied = other.evaluate("navigator.clipboard.readText()")
    assert copied.replace("\r\n", "\n").strip() == text
    other.close()

    chats.press("Escape")
    expect(chats.dialog).to_have_count(0)
    chats.has_focus("Continue in another agent")


def test_move(chats):
    open_chat(chats, SHOPPING)
    chats.click("Move")
    chats.sees("The area decides which agents can see it. The chat stays there, also when it goes on.")
    expect(chats.dialog.get_by_label("Area").locator("option")).to_have_text(["Work", "Bakery website"])
    chats.dialog.get_by_label("Area").select_option(label="Work")
    chats.dialog.get_by_role("button", name="Move").click()
    chats.news(f"{SHOPPING} is now in Work.")
    expect(detail(chats).locator(".detail-kind")).to_contain_text("Work")
    request = chats.asked("chats.move")
    assert request["area"] == "work"
    assert len(request["ids"]) == 1
    chats.page.locator("#news").get_by_role("button", name="Undo").click()
    expect(detail(chats).locator(".detail-kind")).to_contain_text("Personal")


def test_erase(chats):
    open_chat(chats, ORDERS)
    chats.click("Erase")
    expect(chats.dialog).to_contain_text(f"{ORDERS} is erased on all your computers and in the copy. The agent may still have it.")
    expect(chats.dialog).to_contain_text("This can’t be undone")
    chats.has_focus("Cancel")
    chats.press("Escape")
    assert chats.program.called("chats.erase") == []
    chats.click("Erase")
    chats.click("Erase for good")
    chats.news("The chat is erased.")
    expect(rows(chats)).to_have_count(3)
    assert len(chats.program.called("chats.erase")) == 1
    assert chats.page.url.endswith("#/chats")


@pytest.mark.parametrize("late", ["chats.list", "chats.get", "state"])
def test_the_focus_when_a_chat_is_gone(chats, late):
    """Whichever answer comes first: the focus goes to the title, not to a row that disappears a moment later."""
    open_chat(chats, ORDERS)
    chats.settle()
    chats.program.slow[late] = 0.7
    chats.click("Erase")
    chats.click("Erase for good")
    chats.has_focus("Chats")
    expect(rows(chats)).to_have_count(3)
    chats.settle()
    chats.has_focus("Chats")


def test_bring_in_older_chats(chats):
    chats.click("Bring in older chats")
    chats.news("3 older chats were brought in.")
    chats.sees("7 chats")


def test_no_chats_because_no_area_keeps_them(open_app):
    app = open_app("empty", "#/chats")
    app.sees("No chats yet", "Chats are only kept if you want that. You decide it for each area.")
    expect(app.button("Bring in older chats")).to_have_count(0)
    app.link("Go to the areas").click()
    app.title("Areas")


def test_no_chats_yet(open_app):
    def prepare(app):
        app.program.areas[0]["chats"] = "full"

    app = open_app("empty", "#/chats", prepare=prepare)
    app.sees("No chats yet", "Chats of your connected agents show up here, for the areas that keep them.")
    app.click("Bring in older chats")
    app.sees("3 chats")


def test_a_long_chat(open_app):
    def prepare(app):
        app.program.add_chat("codex", "Codex", "Long chat", [("person", f"Message {n}") for n in range(120)])

    app = open_app(path="#/chats", prepare=prepare)
    open_chat(app, "Long chat")
    expect(app.page.locator(".message")).to_have_count(50)
    app.click("Show more (70 left)")
    expect(app.page.locator(".message")).to_have_count(100)
    app.click("Show more (20 left)")
    expect(app.page.locator(".message")).to_have_count(120)
    expect(app.button(re.compile("Show more"), exact=False)).to_have_count(0)


def test_a_chat_that_is_gone(chats):
    chats.expects("chats.get")
    chats.go("#/chats/no-such-chat")
    chats.sees("This chat doesn't exist any more.")


def test_back_to_the_same_place_in_the_list(open_app):
    app = open_app(path="#/chats", width=600)
    open_chat(app, ORDERS)
    app.link("Back to the list").click()
    expect(rows(app).first).to_be_visible()
    app.has_focus(ORDERS)
