"""Home and the frame around all screens."""

import re

import pytest
from playwright.sync_api import expect

from mock.data import CONTESTED, FOREIGN_CHANGES, NEW_COMPUTER, NEW_KIT, REMOVED_ELSEWHERE, SHUT_OUT_AGAIN
from mock.program import DAY, HOUR, MINUTE, Problem, agent, person


def group(app, who):
    return app.page.locator(".group").filter(has=app.page.get_by_role("heading", name=re.compile(f"^{who}")))


def test_what_home_says(app):
    app.title("4 things wait for your OK")
    app.sees("The encrypted copy in OneDrive was brought up to date 2 minutes ago.")
    waiting = app.page.locator(".waiting-box")
    expect(waiting.get_by_role("listitem")).to_have_count(3)
    expect(waiting.get_by_role("listitem").first).to_contain_text("Two different versions")
    working = app.page.locator(".working li")
    expect(working).to_have_count(1)
    expect(working).to_contain_text(re.compile(r"Codex is working on it until \d\d:\d\d"))
    first = app.page.locator(".group").first
    expect(first.get_by_role("heading")).to_have_text("Claude Code, on Laptop")
    expect(first.locator("li").first).to_contain_text("Test shop for payments")
    expect(first.locator("li").first).to_contain_text("NewFactWork")
    app.link("Look at all 4").click()
    app.title("Waiting for your OK")


def test_undo_one_thing(app):
    app.click("Undo: Short answers")
    app.news("Undone: Short answers")
    change = app.asked("activity.undo")
    assert app.program.items[change["id"]]["versions"][-1]["what"] == "deleted"
    newest = app.page.locator(".group").first
    expect(newest.get_by_role("heading")).to_have_text("You, on Laptop")
    expect(newest.locator("li").first).to_contain_text("Deleted")
    expect(app.button("Undo: Short answers")).to_have_count(1)  # to undo the undoing


def test_undo_a_whole_chat(app):
    app.button("Undo all 2 from this chat").first.click()
    expect(app.dialog).to_contain_text("Here Claude Code saved 2 things.")
    app.dialog.get_by_role("button", name="Cancel").click()
    assert app.program.called("activity.undo_chat") == []
    app.button("Undo all 2 from this chat").first.click()
    # One of them was changed on another computer while the dialog was open.
    app.program.put(app.item("Short answers"), person("Desktop"), text="Long answers, please.")
    app.dialog.get_by_role("button", name="Undo all").click()
    expect(app.dialog.get_by_role("heading")).to_have_text("Some things stayed as they are")
    expect(app.dialog).to_contain_text("Short answers This was changed again since then.")
    app.dialog.get_by_role("button", name="Close").last.click()
    app.news("One thing is undone.")
    assert app.asked("activity.undo_chat") == {"agent": "claude-code", "session": "chat-a"}


def test_undo_that_does_not_work(app):
    app.expects("activity.undo")
    app.program.errors["activity.undo"] = [Problem("changed", "This was changed again since then.", "Open it to see its history.")]
    app.click("Undo: Short answers")
    app.news("This was changed again since then. Open it to see its history.")
    expect(app.button("Undo: Short answers")).to_be_visible()


def test_older_things(open_app):
    """Many groups, and one very long one. Nothing is there twice, and nothing is missing."""

    def prepare(app):
        program = app.program
        for n in range(20):
            who = agent("codex", "Codex", session=f"s{n}") if n % 2 else person()
            for k in range(3):
                program.add("fact", "personal", f"Thing {n}-{k}", "text", who, program.ago((n + 1) * DAY + k * MINUTE))
        for k in range(130):
            program.add("fact", "personal", f"Import {k}", "text", agent("hermes", "Hermes", who="import"), program.ago(HOUR + k * 1000))

    app = open_app("empty", prepare=prepare)
    big = group(app, "Hermes, brought in")
    expect(big.locator("li")).to_have_count(5)
    big.get_by_role("button", name="Show more (125 left)").click()
    expect(big.locator("li")).to_have_count(55)
    more = app.button("Show older ones")
    for _ in range(3):
        more.click()
        app.until("!document.querySelector('[aria-busy=true]')")
    expect(more).to_have_count(0)
    expect(app.page.locator(".group")).to_have_count(21)
    expect(big.locator("li")).to_have_count(55)
    titles = app.page.locator(".group a").all_inner_texts()
    assert len(titles) == len(set(titles)) == 55 + 60


def test_the_settings_of_an_area_lead_to_the_area(app):
    app.click("Show older ones")
    link = app.link("Bakery website")
    expect(link).to_have_attribute("href", "#/areas/projects%2Fbakery")
    link.click()
    app.title("Bakery website")


def test_nothing_yet(open_app):
    app = open_app("empty")
    app.title("Everything is fine")
    app.sees("Nothing yet. What your agents save shows up here, and you can undo it.", "No agent is working on a task right now.")
    expect(app.page.locator(".waiting-box")).to_have_count(0)


# ---- the copy ----


def test_the_copy_has_a_problem(open_app):
    def prepare(app):
        app.program.copy_problem = {"code": "full", "message": "OneDrive is full.", "hint": "Make some room there."}

    app = open_app(prepare=prepare)
    app.title("Something needs you")
    app.sees("The copy in OneDrive was last brought up to date 2 minutes ago. Your memory on this computer is fine.")
    expect(app.page.locator(".note.problem p")).to_have_text(["Problem: OneDrive is full.", "Make some room there."])
    expect(app.page.locator(".water")).to_contain_text("The copy needs you")
    app.click("Try again")
    app.title("4 things wait for your OK")
    expect(app.page.locator(".water")).to_contain_text("Copying …")
    app.look()
    expect(app.page.locator(".water")).to_contain_text("Up to date")


@pytest.mark.parametrize(
    ("place", "copied", "problem", "text"),
    [
        (True, False, None, "The first encrypted copy will be made in OneDrive in a moment."),
        (True, False, {"code": "offline", "message": "There is no internet.", "hint": None}, "There is no copy yet. Your memory on this computer is fine."),
        (False, False, None, "Your brain is only on this computer. If the computer breaks, everything in it is lost."),
    ],
)
def test_before_the_first_copy(open_app, place, copied, problem, text):
    def prepare(app):
        app.program.place = app.program.place if place else None
        app.program.copied = app.program.copied if copied else None
        app.program.copy_problem = problem

    app = open_app(prepare=prepare)
    app.sees(text)


def test_notices_of_the_program(open_app):
    def prepare(app):
        app.program.notices = [
            {"id": "a", "level": "warn", "message": "The file “Roses” can't be read.", "hint": "Look at it in your brain folder.", "can_close": False},
            {"id": "b", "level": "info", "message": "Your skills are up to date again.", "hint": None, "can_close": False},
        ]

    app = open_app(prepare=prepare)
    app.title("4 things wait for your OK")
    app.sees("The file “Roses” can't be read.", "Look at it in your brain folder.", "Your skills are up to date again.")
    app.program.notices[0]["level"] = "problem"
    app.look()
    app.title("Something needs you")


def notice(app, about):
    """The notice with these words. A screen reader says them together with each button in it."""
    return app.page.get_by_role("group", name=re.compile(re.escape(about)))


def test_notices_that_the_person_has_to_see(open_app):
    def prepare(app):
        app.program.notices = [CONTESTED, NEW_COMPUTER, REMOVED_ELSEWHERE, NEW_KIT, SHUT_OUT_AGAIN, FOREIGN_CHANGES]

    app = open_app(prepare=prepare)
    app.title("Please look at these 6 things")
    app.sees(NEW_COMPUTER["message"], NEW_COMPUTER["hint"], NEW_KIT["message"], NEW_KIT["hint"], SHUT_OUT_AGAIN["message"], SHUT_OUT_AGAIN["hint"])
    expect(app.page.locator("main .button.main")).to_have_text(["Look at all 4"])  # nothing here is only to be clicked away
    # Only the person may add or remove computers and make kits, so there it is a question. The rest is only news. What the
    # person has to decide can't be closed at all.
    for one, seen, has_way in (
        (CONTESTED, [], True),
        (NEW_COMPUTER, ["That was me"], True),
        (REMOVED_ELSEWHERE, ["That was me"], True),
        (NEW_KIT, ["That was me"], True),
        (SHUT_OUT_AGAIN, ["Got it"], True),
        (FOREIGN_CHANGES, ["Got it"], False),
    ):
        box = notice(app, one["message"])
        expect(box.get_by_role("button")).to_have_text(seen)
        no = ["That was not me"] if one is NEW_COMPUTER else []
        expect(box.get_by_role("link")).to_have_text([*no, "Look at my computers"] if has_way else [])
    for left, one in ((5, FOREIGN_CHANGES), (4, SHUT_OUT_AGAIN)):
        notice(app, one["message"]).get_by_role("button", name="Got it").click()
        app.title(f"Please look at these {left} things")
        app.misses(one["message"])
        assert app.asked("notices.close", times=6 - left) == {"id": one["id"]}
    notice(app, "New laptop").get_by_role("link", name="Look at my computers").click()
    app.title("Computers and recovery")
    app.go("#/home")
    app.title("Please look at these 4 things")  # looking there is not an answer


def test_a_double_click_closes_only_one_notice(open_app):
    """The next one moves up to the same place, and its buttons were there all the time."""

    second = {**NEW_COMPUTER, "id": "computer:computer-9", "message": NEW_COMPUTER["message"].replace("New laptop", "New tablet")}

    def prepare(app):
        app.program.notices = [NEW_COMPUTER, second]

    app = open_app(prepare=prepare)
    first = notice(app, "New laptop").get_by_role("button", name="That was me")
    expect(first).to_be_enabled()
    spot = first.bounding_box()
    x, y = spot["x"] + spot["width"] / 2, spot["y"] + spot["height"] / 2
    app.page.mouse.click(x, y)
    app.title("Please look at this")
    other = app.page.evaluate("([x, y]) => document.elementFromPoint(x, y).closest('button')?.innerText", [x, y])
    assert other == "That was me", "The other one did not move up, so this test shows nothing."
    app.page.mouse.down(click_count=2)
    app.page.mouse.up(click_count=2)
    app.settle()
    assert app.program.called("notices.close") == [{"id": NEW_COMPUTER["id"]}]
    app.has_focus("That was me")
    app.press("Enter")
    app.title("4 things wait for your OK")
    assert app.program.called("notices.close")[-1] == {"id": second["id"]}


def test_the_recovery_kit_comes_first(open_app):
    def prepare(app):
        app.program.kit_saved = False

    app = open_app(prepare=prepare)
    app.title("One step is still open")
    main = app.page.locator("main .button.main")
    expect(main).to_have_count(1)
    expect(main).to_have_text("Save my recovery kit")
    main.click()
    app.title("Make a new recovery kit")


# ---- the frame ----


def test_the_list_of_screens(app):
    screens = {
        "Home": "4 things wait for your OK",
        "Memory": "Memory",
        "Waiting for your OK": "Waiting for your OK",
        "Tasks": "Tasks",
        "Chats": "Chats",
        "Agents": "Agents",
        "Areas": "Areas",
        "Computers": "Computers and recovery",
        "Settings": "Settings",
    }
    navigation = app.page.get_by_role("navigation", name="Screens")
    for name, title in screens.items():
        navigation.get_by_role("link", name=re.compile(f"^{name}")).click()
        app.title(title)
        expect(navigation.locator("[aria-current=page]")).to_have_text(re.compile(f"^{name}"))
        expect(app.page).to_have_title(f"{name} – Mytopus")
        app.has_focus(title)
    app.page.go_back()
    app.title("Computers and recovery")


def test_an_unknown_address_opens_home(app):
    for address in ("#/no-such-screen", "#/__proto__", "#/constructor/x", "#/%00", "#x"):
        app.go(address)
        app.title("4 things wait for your OK")
        app.go("#/tasks")
        app.title("Tasks")


def test_skip_to_the_content(app):
    app.go("#/tasks")
    app.title("Tasks")
    app.page.reload()
    app.title("Tasks")
    app.press("Tab")
    app.has_focus("Skip to the content")
    expect(app.button("Skip to the content")).to_be_in_viewport()
    app.press("Enter")
    app.has_focus("Tasks")


def test_what_happens_elsewhere_shows_up(app):
    """An agent saves something while the page is open."""
    app.program.add("fact", "work", "Fresh from an agent", "text", agent("codex", "Codex", session="new"))
    app.look()
    app.sees("Fresh from an agent")
    expect(app.page.locator("nav .badge")).to_have_text("4")
    app.program.add("instruction", "work", "One more rule", "text", agent("codex", "Codex"), waiting=True, reasons=["New"])
    app.look()
    app.title("5 things wait for your OK")
    expect(app.page.locator("nav .badge")).to_have_text("5")


def test_undo_with_the_keyboard(app):
    app.go("#/memory")
    app.link("Test shop for payments").click()
    app.page.locator(".detail").get_by_role("button", name="Delete").click()
    app.news("Deleted: Test shop for payments")
    app.program.slow["items.restore"] = 0.3
    app.press("Control+z", "Control+z")
    app.news("Undone")
    expect(app.page.locator("#news li")).to_have_count(1)
    assert len(app.program.called("items.restore")) == 1
    expect(app.link("Test shop for payments")).to_be_visible()
