"""Memory: search, read, write, delete, bring back, move and erase."""

import re

import pytest
from playwright.sync_api import expect

from mock.program import DAY, agent, person
from window import in_the_background


@pytest.fixture
def memory(open_app):
    app = open_app(path="#/memory")
    app.title("Memory")
    return app


def open_item(app, title):
    app.link(title).click()
    expect(detail(app).get_by_role("heading", level=2)).to_have_text(title)


def detail(app):
    return app.page.locator(".detail")


def rows(app):
    return app.page.locator(".rows .row")


# ---- find ----


def test_list(memory):
    memory.sees("20 entries", "Choose an entry from the list to read it.")
    expect(rows(memory)).to_have_count(20)
    row = rows(memory).filter(has_text="Colours of the bakery")
    expect(row).to_contain_text("Dark blue #1d3557 for text")
    expect(row.locator(".meta")).to_have_text(re.compile("Fact.*Bakery website.*2 days ago"))
    expect(rows(memory).filter(has_text="Opening hours").first).to_contain_text("Two versions")
    expect(rows(memory).filter(has_text="Check a page").first).to_contain_text("Waits for your OK")


def test_search(memory):
    before = len(memory.program.called("items.list"))
    memory.page.get_by_role("searchbox", name="Search your memory").press_sequentially("website", delay=15)
    memory.sees("2 entries found")
    asked = memory.program.called("items.list")[before:]
    assert asked[-1]["query"] == "website"
    assert len(asked) < 4, "It asks for every letter."

    # The question stays when another screen was open in between.
    memory.go("#/tasks")
    memory.title("Tasks")
    memory.go("#/memory")
    expect(memory.page.get_by_role("searchbox")).to_have_value("website")
    memory.sees("2 entries found")
    memory.page.get_by_role("searchbox").fill("no such words")
    memory.sees("Nothing found")
    memory.click("Show everything")
    memory.sees("20 entries")
    expect(memory.page.get_by_role("searchbox")).to_have_value("")


def test_filters(memory):
    memory.field("Area").select_option(label="Bakery website")
    memory.field("Kind").select_option(label="Skill")
    memory.sees("One entry found")
    question = memory.program.called("items.list")[-1]
    assert (question["area"], question["kind"]) == ("projects/bakery", "skill")
    assert "area" not in [value for value in memory.field("Kind").locator("option").evaluate_all("all => all.map((one) => one.value)")]


def test_a_late_answer_does_not_win(memory):
    """The answer to the first letters comes after the answer to the whole word."""
    memory.program.slow["items.list"] = 0.6
    memory.page.get_by_role("searchbox").fill("pay")
    memory.page.wait_for_timeout(300)
    memory.program.slow.clear()
    memory.page.get_by_role("searchbox").fill("pnpm")
    memory.sees("One entry found")
    memory.page.wait_for_timeout(700)
    memory.sees("One entry found")
    expect(rows(memory)).to_have_text([re.compile("The website uses pnpm")])


def test_many_entries(open_app):
    def prepare(app):
        for n in range(150):
            app.program.add("fact", "personal", f"Entry {n}", "text", person(), app.program.ago(n * 1000), logged=False)

    app = open_app("empty", "#/memory", prepare=prepare)
    expect(rows(app)).to_have_count(60)
    app.click("Show more (90 left)")
    expect(rows(app)).to_have_count(120)
    app.program.add("fact", "personal", "Newest", "text", person())
    app.look()
    expect(rows(app).first).to_contain_text("Newest")
    expect(rows(app)).to_have_count(120)
    app.click("Show more (31 left)")
    expect(rows(app)).to_have_count(151)


def test_empty_memory(open_app):
    app = open_app("empty", "#/memory")
    app.sees("Your memory is still empty")
    app.link("Look at my agents").click()
    app.title("Agents")


# ---- read ----


def test_read(memory):
    open_item(memory, "Write release notes")
    page = detail(memory)
    expect(page).to_contain_text("Claude Code, brought in on Laptop")
    expect(page.locator(".lines li").nth(2)).to_have_text("description: Turns a list of changes into release notes.")
    expect(page.get_by_role("heading", name="2 more files")).to_be_visible()
    memory.fold("scripts/collect.py").click()
    memory.sees("for line in sys.stdin:")
    memory.fold("logo.png").click()
    memory.sees("This file is not a text, so it can’t be shown here.")
    expect(memory.fold("logo.png")).to_contain_text("48.2 kB")


def test_history(memory):
    open_item(memory, "Release day is Thursday")
    history = memory.page.locator(".version")
    expect(history).to_have_count(2)
    expect(history.first).to_contain_text("Used now")
    history.nth(0).locator("summary").click()
    expect(history.nth(0).locator("li.add .line")).to_have_text(["We publish on Thursdays at 10:00, never on Fridays."])
    expect(history.nth(0).locator("li.gone .line")).to_have_text(["We publish on Fridays at 10:00."])
    expect(memory.button("Go back to this version")).to_have_count(0)
    history.nth(1).locator("summary").click()
    memory.click("Go back to this version")
    memory.news("The older version is used again.")
    expect(history).to_have_count(3)
    saved = memory.asked("items.save")
    assert (saved["text"], saved["tags"]) == ("We publish on Fridays at 10:00.", ["release"])


def test_go_back_although_somebody_was_faster(open_app):
    """An older version never takes the place of something that the person has not seen."""
    app = open_app(path="#/memory", prepare=in_the_background)
    app.expects("items.save")
    open_item(app, "Release day is Thursday")
    history = app.page.locator(".version")
    history.nth(1).locator("summary").click()
    app.sees("Go back to this version")
    app.program.put(app.item("Release day is Thursday"), agent("codex", "Codex"), text="We publish on Mondays.")
    app.click("Go back to this version")
    app.news("Somebody changed this in the meantime. Look at the newest version first.")
    expect(detail(app).locator(".lines").first).to_have_text("We publish on Mondays.")
    app.click("Go back to this version")
    app.news("The older version is used again.")
    expect(detail(app).locator(".lines").first).to_have_text("We publish on Fridays at 10:00.")


def test_long_history(open_app):
    def prepare(app):
        one = app.program.add("fact", "personal", "Often changed", "0", person(), app.program.ago(DAY))
        for n in range(1, 12):
            app.program.put(one, person(), app.program.ago(DAY - n * 1000), text=str(n))

    app = open_app("empty", "#/memory", prepare=prepare)
    open_item(app, "Often changed")
    expect(app.page.locator(".version")).to_have_count(5)
    app.click("Show 7 older versions")
    expect(app.page.locator(".version")).to_have_count(12)


def test_something_that_is_gone(memory):
    memory.expects("items.get")
    memory.go("#/memory/no-such-thing")
    memory.sees("This doesn't exist any more.")
    expect(memory.button("Try again")).to_have_count(0)


def test_two_versions_and_waiting_lead_to_the_decision(memory):
    memory.link("Opening hours").click()
    memory.sees("There are two different versions of this.")
    memory.link("Choose one").click()
    memory.title("Waiting for your OK")
    memory.sees("Choose the one that is right.")
    memory.go(f"#/memory/{memory.item('Check a page')}")
    memory.sees("Something new for this waits for your OK.")
    memory.link("Look at it").click()
    expect(detail(memory).get_by_role("heading", level=2)).to_have_text("Check a page")
    memory.sees("OK, use it")


# ---- write ----


def test_write_a_fact(memory):
    memory.link("New entry").click()
    memory.has_focus("New entry")
    memory.click("Save")
    memory.sees("Write a short title.", "Write something here.")
    memory.has_focus("Title")
    memory.field("Title").fill("  The oven  ")
    memory.field("Text").fill("It needs 20 minutes to get hot.\n\nDon't open it.")
    memory.page.locator(".split-detail").get_by_label("Area", exact=True).select_option(label="Work")
    memory.fold("Tags").click()
    memory.field("Tags").fill("oven, heat ,, oven,warm")
    memory.click("Save")
    memory.news("Saved: The oven")
    assert memory.asked("items.save") == {
        "kind": "fact",
        "area": "work",
        "title": "The oven",
        "text": "It needs 20 minutes to get hot.\n\nDon't open it.",
        "tags": ["oven", "heat", "warm"],
    }
    expect(detail(memory).get_by_role("heading", level=2)).to_have_text("The oven")
    # Going back leads to the list, not to an empty form.
    memory.page.go_back()
    memory.sees("Choose an entry from the list to read it.")


def test_write_a_skill(memory):
    memory.link("New entry").click()
    memory.tick("Skill")
    memory.field("Title").fill("Bröt backen: ganz einfach!")
    memory.field("When should an agent use it?").fill('When I say "bread"')
    memory.field("Text").fill("1. Flour\n2. Water")
    memory.click("Save")
    saved = memory.asked("items.save")
    assert saved["kind"] == "skill"
    assert saved["text"] == '---\nname: bro-t-backen-ganz-einfach\ndescription: "When I say \\"bread\\""\n---\n\n1. Flour\n2. Water'


def test_a_password_in_the_text(memory):
    memory.expects("items.save")
    memory.link("New entry").click()
    memory.field("Title").fill("Shop")
    memory.field("Text").fill("password: 1234")
    memory.click("Save")
    memory.sees("This text looks like it has a password in it.", "Keep passwords in a password manager instead.")
    memory.field("Text").fill("The password is in the safe. password: see there")
    memory.click("Save")
    memory.click("Save it anyway")
    memory.news("Saved: Shop")
    assert memory.asked("items.save")["even_if_secret"] is True


def test_edit(memory):
    open_item(memory, "Test shop for payments")
    memory.click("Edit")
    memory.has_focus("Edit")
    expect(memory.field("Text")).to_have_value("Try payments only in the test shop. It never charges anyone.")
    expect(memory.field("Fact")).to_have_count(0)  # the kind stays
    memory.field("Text").fill("Always use the test shop.")
    memory.click("Save")
    memory.news("Saved: Test shop for payments")
    expect(detail(memory).locator(".lines").first).to_have_text("Always use the test shop.")
    request = memory.asked("items.save")
    assert request["id"] == memory.item("Test shop for payments")
    assert len(request["heads"]) == 1
    assert "files" not in request


def test_edit_a_file_of_a_skill(memory):
    open_item(memory, "Write release notes")
    memory.click("Edit")
    expect(memory.fold("logo.png")).to_have_count(0)
    memory.fold("scripts/collect.py").click()
    memory.field("Text of the file").fill("print('new')")
    memory.click("Save")
    memory.news("Saved: Write release notes")
    assert memory.asked("items.save")["files"] == [{"path": "scripts/collect.py", "text": "print('new')"}]


@pytest.mark.parametrize("button", ["Use my text", "Use the other one"])
def test_somebody_else_was_faster(memory, button):
    memory.expects("items.save")
    open_item(memory, "Short answers")
    memory.click("Edit")
    memory.field("Text").fill("One sentence is enough.")
    memory.program.put(memory.item("Short answers"), agent("codex", "Codex", computer="Desktop"), text="Three sentences at most.")
    memory.click("Save")
    memory.sees("Somebody changed this while you were writing.", "Your text is still here. Nothing is lost.")
    expect(memory.page.locator(".note")).to_contain_text("Changed by: Codex, on Desktop")
    expect(memory.page.locator(".note li.add .line")).to_have_text(["Three sentences at most."])
    expect(memory.field("Text")).to_have_value("One sentence is enough.")
    memory.click(button)
    wanted = "One sentence is enough." if button == "Use my text" else "Three sentences at most."
    expect(detail(memory).locator(".lines").first).to_have_text(wanted)
    memory.go("#/tasks")  # nothing asks whether something is lost
    memory.title("Tasks")


def test_what_somebody_else_changed_is_not_mine(memory):
    """The person has written nothing yet, so there is nothing that they could lose."""
    open_item(memory, "Short answers")
    memory.click("Edit")
    memory.program.put(memory.item("Short answers"), agent("codex", "Codex"), title="Very short answers", text="Three sentences at most.")
    memory.look()
    expect(memory.page.locator(".rows").get_by_text("Very short answers")).to_be_visible()
    memory.settle()
    memory.click("Cancel")
    expect(memory.dialog).to_have_count(0)
    expect(detail(memory).locator(".lines").first).to_have_text("Three sentences at most.")


def test_nothing_written_is_lost_by_accident(memory):
    memory.link("New entry").click()
    memory.field("Text").fill("A long thought")
    memory.link("Tasks").click()
    expect(memory.dialog).to_contain_text("It is not saved yet.")
    memory.has_focus("Keep writing")
    memory.press("Escape")
    expect(memory.dialog).to_have_count(0)
    expect(memory.field("Text")).to_have_value("A long thought")
    assert memory.page.url.endswith("#/memory/new")

    memory.page.reload()
    assert memory.questions == ["beforeunload"]

    memory.field("Text").fill("Another thought")
    memory.click("Cancel")
    memory.dialog.get_by_role("button", name="Throw it away").click()
    expect(memory.field("Text")).to_have_count(0)
    memory.go("#/tasks")  # nothing asks any more
    memory.title("Tasks")


def test_going_back_asks_too(memory):
    memory.link("New entry").click()
    memory.field("Text").fill("A long thought")
    memory.page.go_back()
    memory.dialog.get_by_role("button", name="Keep writing").click()
    expect(memory.field("Text")).to_have_value("A long thought")
    memory.link("Tasks").click()
    memory.dialog.get_by_role("button", name="Throw it away").click()
    memory.title("Tasks")


def test_cancel_without_a_change_asks_nothing(memory):
    open_item(memory, "Short answers")
    memory.click("Edit")
    memory.field("Text").fill("x")
    memory.field("Text").fill("I like short answers with the result first. Details only when I ask for them.")
    memory.click("Cancel")
    expect(memory.button("Edit")).to_be_visible()
    expect(memory.dialog).to_have_count(0)


def test_hidden_characters_in_a_field(memory):
    memory.link("New entry").click()
    memory.field("Title").fill("Odd")
    memory.field("Text").fill("pay\u200bpal and \u202e turned")
    memory.sees("There are 2 hidden characters in this text.")
    memory.click("Remove them")
    expect(memory.field("Text")).to_have_value("paypal and  turned")
    memory.misses("hidden characters in this text")


# ---- take away and bring back ----


def test_delete_and_undo(memory):
    open_item(memory, "Short answers")
    detail(memory).get_by_role("button", name="Delete").click()
    memory.news("Deleted: Short answers")
    expect(memory.link("Short answers")).to_have_count(0)
    memory.sees("19 entries")
    memory.page.locator("#news").get_by_role("button", name="Undo").click()
    expect(memory.link("Short answers")).to_be_visible()


def test_bring_back(memory):
    ids = [memory.item("Short answers"), memory.item("My time zone")]
    memory.program.do_items_delete(ids)
    memory.click("Show deleted entries")
    memory.sees("These entries are deleted", "2 entries found")
    memory.link("Short answers").click()
    memory.sees("This entry is deleted.")
    expect(memory.button("Edit")).to_have_count(0)
    detail(memory).get_by_role("button", name="Bring back").click()
    memory.news("Back again: Short answers")
    expect(memory.button("Edit")).to_be_visible()
    memory.sees("One entry found")
    memory.click("Back to the memory")
    memory.sees("19 entries")


def test_several_at_once(memory):
    memory.click("Select")
    expect(memory.button("Delete")).to_be_disabled()
    for title in ("Short answers", "My time zone"):
        rows(memory).filter(has_text=title).locator("label").click()
        expect(memory.field(title)).to_be_checked()
    memory.sees("2 selected")
    memory.click("Move")
    memory.dialog.get_by_label("Area").select_option(label="Work")
    memory.dialog.get_by_role("button", name="Move").click()
    memory.news("2 entries are now in Work.")
    assert sorted(memory.asked("items.move")["ids"]) == sorted([memory.item("Short answers"), memory.item("My time zone")])

    memory.click("Select")
    memory.click("Select all")
    memory.sees("20 selected")
    memory.click("Delete")
    memory.news("20 entries are deleted.")
    memory.sees("Your memory is still empty")
    memory.press("Control+z")
    memory.sees("20 entries")
    memory.click("Select")
    memory.click("Cancel")
    expect(memory.button("Select")).to_be_visible()


def test_move_and_undo(memory):
    open_item(memory, "Short answers")
    memory.fold("More").click()
    memory.click("Move to another area")
    memory.sees("The area decides which agents can see it.")
    memory.dialog.get_by_label("Area").select_option(label="Bakery website")
    memory.dialog.get_by_role("button", name="Move").click()
    memory.news("Short answers is now in Bakery website.")
    expect(detail(memory).locator(".detail-kind")).to_contain_text("Bakery website")
    memory.page.locator("#news").get_by_role("button", name="Undo").click()
    expect(detail(memory).locator(".detail-kind")).to_contain_text("Personal")


@pytest.mark.parametrize("late", ["items.list", "items.get", "state"])
@pytest.mark.parametrize("button", ["Delete", "Erase for good"])
def test_the_focus_when_something_is_gone(memory, button, late):
    """Whichever answer comes first: the focus goes to the title, not to a row that disappears a moment later."""
    open_item(memory, "Short answers")
    memory.fold("More").click()
    memory.settle()
    memory.program.slow[late] = 0.7
    memory.click(button)
    if button != "Delete":
        memory.dialog.get_by_role("button", name=button).click()
    memory.has_focus("Memory")
    expect(memory.page.locator(".rows").get_by_role("link", name="Short answers")).to_have_count(0)
    memory.settle()
    memory.has_focus("Memory")


def test_the_page_hears_of_the_erasing_first(memory):
    """It loads what is open again after every change, and that can be before it knows that the erasing worked."""
    open_item(memory, "Short answers")
    memory.fold("More").click()
    memory.settle()
    erasing = memory.hold("items.erase")
    before = len(memory.program.called("items.get"))
    memory.click("Erase for good")
    memory.dialog.get_by_role("button", name="Erase for good").click()
    erasing.wait_for(1)
    erasing.arrive(0)
    memory.asked("items.get", before + 1)
    erasing.answer(0)
    memory.has_focus("Memory")
    expect(memory.dialog).to_have_count(0)
    memory.misses("This doesn't exist any more.")


def test_erase_for_good(memory):
    memory.program.still_seen = [{"agent_name": "Codex", "path": "C:\\Users\\sam\\.codex\\old.md"}]
    open_item(memory, "Short answers")
    one = memory.item("Short answers")
    memory.fold("More").click()
    memory.click("Erase for good")
    expect(memory.dialog).to_contain_text("This can’t be undone, not even with your recovery kit.")
    memory.has_focus("Cancel")
    memory.press("Enter")
    expect(memory.dialog).to_have_count(0)
    assert memory.program.called("items.erase") == []
    memory.has_focus("Erase for good")
    memory.press("Enter")
    memory.dialog.get_by_role("button", name="Erase for good").click()
    memory.sees("These agents still have a copy of their own.", "C:\\Users\\sam\\.codex\\old.md")
    memory.dialog.get_by_role("button", name="Close").last.click()
    assert memory.asked("items.erase") == {"id": one}
    expect(memory.link("Short answers")).to_have_count(0)
    memory.has_focus("Memory")
