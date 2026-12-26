"""When something is not as usual: the program is closed, the brain can't be opened, answers are slow or wrong."""

import pytest
from playwright.sync_api import expect

from mock.data import ONE_DRIVE
from mock.program import Problem
from window import in_the_background

HOME = "4 things wait for your OK"
CODE = "0123456789ABCDEFGHJKMNPQR"


# ---- the program does not answer ----


def test_the_program_is_closed_for_a_while(app):
    app.go("#/memory")
    app.sees("20 entries")
    app.silence()
    app.look()
    banner = app.page.locator(".banner").get_by_role("alert")
    expect(banner).to_contain_text("Mytopus does not answer.")
    expect(banner).to_contain_text("Nothing is lost.")
    app.sees("20 entries")  # what was there can still be read
    app.link("Colours of the bakery").click()
    expect(app.page.locator(".detail")).to_contain_text("Mytopus does not answer.")

    app.silence(False)
    app.program.add("fact", "work", "Came in between", "text")
    app.look()
    expect(app.page.locator(".banner")).to_have_count(0)
    app.sees("21 entries", "Came in between")
    expect(app.page.locator(".detail")).to_contain_text("Dark blue #1d3557 for text")


def test_an_action_without_an_answer(app):
    expect(app.button("Undo: Short answers")).to_be_visible()
    app.silence()
    app.click("Undo: Short answers")
    app.news("Mytopus does not answer.")
    expect(app.button("Undo: Short answers")).to_be_enabled()


def test_start_without_an_answer(open_app):
    app = open_app(start=False, prepare=in_the_background)
    app.silence()
    app.start()
    app.title("Mytopus does not answer.")
    app.try_again()
    app.title("Mytopus does not answer.")
    app.silence(False)
    app.click("Try again")
    app.title(HOME)


# ---- the brain can't be opened ----


@pytest.mark.parametrize(
    ("phase", "title", "text"),
    [
        ("locked", "Mytopus can’t open your brain right now", "Nothing is lost. Often it is enough to sign in to the computer again."),
        ("newer", "This computer needs a newer Mytopus", "Install the newest version here, then try again."),
    ],
)
def test_it_can_not_be_opened(open_app, phase, title, text):
    def prepare(app):
        app.program.phase = phase
        in_the_background(app)

    app = open_app(prepare=prepare)
    app.title(title)
    app.sees(text)
    # Only the program knows why the keys can't be read.
    expect(app.page.locator(".note")).to_have_count(1 if phase == "locked" else 0)
    app.try_again()
    app.title(title)
    app.program.phase = "ready"
    app.click("Try again")
    app.title(HOME)


def test_it_is_locked_while_somebody_uses_it(app):
    app.go("#/computers")
    app.click("Remove: Desktop")
    app.program.phase = "locked"
    app.look()
    app.title("Mytopus can’t open your brain right now")
    expect(app.dialog).to_have_count(0)
    app.has_focus("Mytopus can’t open your brain right now")  # so a screen reader reads it
    app.program.phase = "ready"
    app.look()
    app.title("Computers and recovery")


def test_this_computer_was_removed(open_app):
    def prepare(app):
        app.program.phase = "removed"

    app = open_app(prepare=prepare)
    app.title("This computer was removed")
    app.sees("What is stored here stays here, but nothing new comes in.", "If that was a mistake, add this computer again.")
    app.click("Add this computer again")
    app.title("What is this computer called?")
    app.click("Next")
    app.title("Where is your copy?")
    app.tick("OneDrive")
    app.click("Next")
    app.field("Code from the other computer").fill(CODE)
    app.click("Next")
    app.click("Yes, the same number")
    app.title("Which agents should share the memory?")
    assert app.asked("setup.join_start")["place"] == {"type": "folder", "path": ONE_DRIVE}


def test_agents_of_a_removed_computer(open_app):
    def prepare(app):
        app.program.phase = "removed"

    app = open_app(prepare=prepare)
    app.click("Take Mytopus out of my agents")
    expect(app.dialog).to_contain_text("Nothing changes on your other computers.")
    app.click("Cancel")
    app.click("Take Mytopus out of my agents")
    app.click("Take it out")
    app.sees("Your agents on this computer no longer use Mytopus.")
    assert not any(agent["connected"] for agent in app.program.agents)
    app.misses("Take Mytopus out of my agents")
    assert "Your agents on this computer no longer use Mytopus." in app.focused()  # so a screen reader reads it
    app.click("Add this computer again")
    app.title("What is this computer called?")


def test_agents_of_a_removed_computer_that_stay(open_app):
    """Says which ones and why. Then the person can put it right and try again."""

    def prepare(app):
        app.program.phase = "removed"
        codex = next(one for one in app.program.agents if one["id"] == "codex")
        codex["problem"] = {"code": "agent_file", "message": "The file settings.json has a mistake in line 4.", "hint": "Correct it, then try again."}

    app = open_app(prepare=prepare)
    app.click("Take Mytopus out of my agents")
    app.click("Take it out")
    problem = app.page.get_by_role("alert")
    expect(problem).to_have_count(1)
    expect(problem).to_contain_text("Codex still has something from Mytopus.")
    expect(problem).to_contain_text("The file settings.json has a mistake in line 4. Correct it, then try again.")
    app.has_focus("Take Mytopus out of my agents")
    next(one for one in app.program.agents if one["id"] == "codex")["problem"] = None
    app.press("Enter")
    app.click("Take it out")
    app.sees("Your agents on this computer no longer use Mytopus.")
    expect(problem).to_have_count(0)


def test_a_dialog_only_goes_away_with_the_page_behind_it(open_app):
    """Something else can change at any time, for example because the answer to a click before comes late."""

    def prepare(app):
        app.program.phase = "removed"

    app = open_app(prepare=prepare)
    app.click("Take Mytopus out of my agents")
    app.sees("Take Mytopus out of your agents?")
    app.program.revision += 1
    seen = len(app.program.called("state"))
    app.look()
    app.asked("state", times=seen + 1)
    app.settle()
    expect(app.dialog).to_have_count(1)
    app.program.phase = "newer"
    app.look()
    app.title("This computer needs a newer Mytopus")
    expect(app.dialog).to_have_count(0)
    app.has_focus("This computer needs a newer Mytopus")


# ---- slow and wrong answers ----


def test_loading_is_only_shown_when_it_takes_long(app):
    app.program.slow["items.list"] = 1
    app.go("#/memory")
    app.sees("Loading …")
    app.sees("20 entries")
    app.misses("Loading …")
    app.program.slow.clear()
    app.program.slow["tasks.list"] = 0.1
    app.page.evaluate(
        """() => {
          window.texts = [];
          new MutationObserver(() => window.texts.push(document.querySelector('main').innerText)).observe(document.querySelector('main'), { childList: true, subtree: true });
        }"""
    )
    app.go("#/tasks")
    app.sees("Collect ideas for the winter menu")
    assert not any("Loading" in text for text in app.page.evaluate("window.texts"))


def test_a_slow_start(open_app):
    app = open_app(start=False)
    app.program.slow["state"] = 1
    app.page.goto(app.server.address)
    app.sees("Loading …")
    app.program.slow.clear()
    app.title(HOME)


def test_an_error_while_loading_again(app):
    """The list stays, and the person can try again."""
    app.expects("items.list")
    app.go("#/memory")
    app.sees("20 entries")
    app.program.errors["items.list"] = [Problem("internal", "Something went wrong inside of Mytopus.", "Try it again.")]
    app.program.revision += 1
    app.look()
    app.sees("Something went wrong inside of Mytopus.", "20 entries")
    app.link("Short answers").click()
    app.sees("I like short answers with the result first.")
    app.click("Try again")
    app.misses("Something went wrong inside of Mytopus.")


def test_an_error_on_the_first_try(app):
    app.expects("chats.list")
    app.program.errors["chats.list"] = [Problem("internal", "Something went wrong inside of Mytopus.")]
    app.go("#/chats")
    app.sees("Something went wrong inside of Mytopus.")
    app.click("Try again")
    app.sees("4 chats")


def test_a_mistake_in_the_app_itself(app):
    """An answer that is not as in the contract. The person gets a plain page instead of half a screen."""
    app.program.do_tasks_list = lambda **question: {"tasks": None, "warnings": []}
    app.go("#/tasks")
    app.title("This page has stopped working")
    app.button("Load the page again").focus()
    app.program.revision += 1
    app.look()
    app.settle()
    app.has_focus("Load the page again")  # the app goes on asking, but the page stays as it is
    assert app.program.complaints != []
    assert any("TypeError" in line for line in app.console)
    app.program.complaints.clear()
    app.console.clear()
    del app.program.do_tasks_list
    app.click("Load the page again")
    app.title("Tasks")


def test_two_things_at_once(app):
    """A second click does nothing while the first one still works."""
    app.program.slow["activity.undo"] = 0.5
    undo = app.button("Undo: Short answers")
    undo.click()
    expect(undo).to_have_attribute("aria-busy", "true")
    undo.click(force=True)
    app.news("Undone: Short answers")
    assert len(app.program.called("activity.undo")) == 1
