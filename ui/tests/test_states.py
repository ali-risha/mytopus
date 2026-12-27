"""When something is not as usual: the program is closed, the brain can't be opened, answers are slow or wrong."""

import pytest
from playwright.sync_api import expect

from mock.data import GOOGLE_DRIVE, ONE_DRIVE
from mock.program import Problem
from window import BROWSER, in_the_background

HOME = "4 things wait for your OK"
CONTESTED = "This computer is shut out until you decide"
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
        ("locked", "Mytopus can’t open your brain right now", "Nothing is lost. Often it is enough to restart the computer."),
        ("damaged", "Mytopus can’t read your brain on this computer any more", "Set up this computer again to get your brain back from the encrypted copy or from another computer."),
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
    # Only the program knows why something can't be read.
    expect(app.page.locator(".note")).to_have_count(0 if phase == "newer" else 1)
    app.try_again()
    app.title(title)
    app.news("It still does not work.")
    app.program.phase = "ready"
    app.click("Try again")
    app.title(HOME)


def test_it_is_locked_while_somebody_uses_it(app):
    app.go("#/areas/work")
    app.fold("Delete this area").click()
    app.click("Delete the area")
    expect(app.dialog).to_have_count(1)
    app.becomes("locked")
    app.title("Mytopus can’t open your brain right now")
    expect(app.dialog).to_have_count(0)
    app.has_focus("Mytopus can’t open your brain right now")  # so a screen reader reads it
    app.becomes("ready")
    app.title("Work")


@pytest.fixture
def closed_app(open_app):
    def open_it(phase):
        def prepare(app):
            app.program.phase = phase

        return open_app(prepare=prepare)

    return open_it


def ways(app):
    return [text.split("\n")[0] for text in app.page.locator(".way").all_inner_texts()]


@pytest.mark.parametrize(("phase", "first", "second"), [("locked", "Try again", "Set up this computer again"), ("damaged", "Set up this computer again", "Try again")])
def test_what_helps_most_comes_first(closed_app, phase, first, second):
    app = closed_app(phase)
    expect(app.page.locator(".actions .button")).to_have_text([first, second])
    expect(app.page.locator(".actions .button.main")).to_have_text(first)
    app.click("Set up this computer again")
    app.has_focus("Set up this computer again")
    app.sees("Only what had not reached the copy yet will be missing. The old files stay on this computer, in the data folder of Mytopus.")
    expect(app.page.locator(".note")).to_have_count(1 if phase == "locked" else 0)
    assert ways(app) == ["Use my recovery kit", "Add this computer", "Start new"]
    # Up to here, nothing has happened, and nothing happens on the way back.
    app.click("Back")
    app.button(first)
    app.page.locator(".actions").wait_for()
    assert not any(method.startswith("setup.") and method != "setup.look" for method, _ in app.program.calls)


def test_set_up_again_with_the_kit(closed_app):
    app = closed_app("damaged")
    app.click("Set up this computer again")
    app.button("Use my recovery kit", exact=False).click()
    app.click("Next")
    app.title("Where is your copy?")
    app.click("Next")
    app.field("Recovery key").fill(app.program.key)
    app.click("Next")
    app.title("Which of these computers do you still have?")
    place = {"type": "folder", "path": ONE_DRIVE}
    assert app.asked("setup.recover_open") == {"key": app.program.key, "place": place, "put_aside": True}
    app.answer("Laptop", "It is this computer, set up again")
    app.answer("Desktop", "I still have it")
    app.click("Next")
    app.title("Which agents should share the memory?")
    assert app.asked("setup.recover")["remove"] == ["computer-1"]
    app.click("Not now")
    app.click("Open Mytopus")
    app.title(HOME)
    app.go("#/computers")
    app.sees("Desktop")
    app.fold("2 removed computers").click()
    app.sees("Old laptop")


def test_set_up_again_from_another_computer(closed_app):
    app = closed_app("locked")
    app.click("Set up this computer again")
    app.button("Add this computer", exact=False).click()
    app.click("Next")
    app.title("Where is your copy?")
    app.click("Next")
    app.field("Code from the other computer").fill(CODE)
    app.click("Next")
    app.click("Yes, the same number")
    app.title("Which agents should share the memory?")
    assert app.asked("setup.join_start")["put_aside"] is True


def test_set_up_again_with_a_new_brain(closed_app):
    """It goes wrong at first. Then everything is as before, and the person can still go back."""
    app = closed_app("damaged")
    app.expects("setup.create")
    app.program.errors["setup.create"] = [Problem("busy", "Another program is using the brain right now.", "Try again in a moment.")]
    app.click("Set up this computer again")
    app.button("Start new", exact=False).click()
    app.click("Next")
    app.title("Where should your copy be?")
    app.tick("Google Drive")
    app.click("Next")
    app.sees("Another program is using the brain right now.")
    app.click("Back")
    app.click("Back")
    app.title("Set up this computer again")
    app.click("Back")
    app.title("Mytopus can’t read your brain on this computer any more")
    app.click("Set up this computer again")
    app.button("Start new", exact=False).click()
    app.click("Next")
    app.tick("Google Drive")
    app.click("Next")
    app.title("Your recovery kit")
    assert [params["put_aside"] for params in app.program.called("setup.create")] == [True, True]
    assert app.asked("copy.set") == {"place": {"type": "folder", "path": GOOGLE_DRIVE}}


def test_the_brain_works_again_before_the_new_set_up(closed_app):
    app = closed_app("locked")
    app.click("Set up this computer again")
    app.button("Use my recovery kit", exact=False).click()
    app.title("What is this computer called?")
    app.program.phase = "ready"
    app.look()
    app.title(HOME)
    app.news("Mytopus can open your brain again, so there is nothing to set up.")


def test_this_computer_was_removed(open_app):
    def prepare(app):
        app.program.phase = "removed"

    app = open_app(prepare=prepare)
    app.title("This computer was removed")
    app.sees("Desktop removed it on", "What is stored here stays here, but nothing new comes in.", "If that was a mistake, add this computer again.")
    # A thief can do this too, so the person hears what to do then.
    app.sees("Was that not you?", "Then somebody else may be using one of your computers or your recovery kit.")
    expect(app.button("That was not me")).to_be_visible()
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
    asked = app.asked("setup.join_start")
    assert (asked["place"], "put_aside" in asked) == ({"type": "folder", "path": ONE_DRIVE}, False)


def test_removed_with_a_recovery_kit(open_app):
    def prepare(app):
        app.program.phase = "removed"
        app.program.removed_by = [{"id": "kit-1", "name": None, "at": app.program.now()}]

    app = open_app(prepare=prepare)
    app.sees("It was removed with a recovery kit on", "Was that not you?")


def test_the_recovery_kit_on_a_removed_computer(open_app):
    """Somebody who has no other computer left gets their brain back here."""

    def prepare(app):
        app.program.phase = "removed"

    app = open_app(prepare=prepare)
    app.click("Use my recovery kit")
    app.title("What is this computer called?")
    app.click("Next")
    app.title("Where is your copy?")
    app.tick("OneDrive")
    app.click("Next")
    app.field("Recovery key").fill(app.program.key)
    app.click("Next")
    app.title("Which of these computers do you still have?")
    assert app.asked("setup.recover_open")["place"] == {"type": "folder", "path": ONE_DRIVE}


def test_a_removed_computer_is_in_again(open_app):
    """Another computer has brought it back while the person was about to set it up."""

    def prepare(app):
        app.program.phase = "removed"

    app = open_app(prepare=prepare)
    app.click("Add this computer again")
    app.title("What is this computer called?")
    app.program.phase = "ready"
    app.look()
    app.title(HOME)
    app.news("Mytopus can open your brain again, so there is nothing to set up.")


def test_a_shut_out_computer_that_cannot_reach_the_copy(open_app):
    """Then it can't hear that it is in again."""

    def prepare(app):
        app.program.phase = "contested"
        app.program.copy_problem = {"code": "offline", "message": "OneDrive is away for a moment.", "hint": "Look at your connection."}

    app = open_app(prepare=prepare)
    app.title(CONTESTED)
    app.sees("OneDrive is away for a moment.", "Look at your connection.")


def test_a_computer_in_a_quarrel(open_app):
    """It is out until the person decides on another computer. This one asks the copy whether that has happened."""

    def prepare(app):
        app.program.phase = "contested"
        app.program.after_a_look = ["contested", "ready"]

    app = open_app(prepare=prepare)
    app.title(CONTESTED)
    app.sees("Desktop removed it on", "Whoever removed it was shut out too", "You can decide here with your recovery kit, or on another one of your computers.")
    app.misses("Was that not you?")
    app.click("Try again")
    app.news("This computer is still shut out.")
    app.title(CONTESTED)
    app.click("Try again")
    app.title(HOME)
    assert len(app.program.called("copy.now")) == 2


def test_the_person_has_decided_for_another_computer(open_app):
    def prepare(app):
        app.program.phase = "contested"
        app.program.after_a_look = ["removed"]

    app = open_app(prepare=prepare)
    app.click("Try again")
    app.title("This computer was removed")
    app.misses("This computer is still shut out.")


def test_nobody_decides_about_the_quarrel(open_app):
    """Without another computer, the recovery kit decides."""

    def prepare(app):
        app.program.phase = "contested"

    app = open_app(prepare=prepare)
    app.click("Set up this computer again")
    app.button("Use my recovery kit", exact=False).click()
    app.title("What is this computer called?")
    app.click("Back")
    app.click("Back")
    app.title(CONTESTED)
    app.has_focus(CONTESTED)


def test_a_removed_computer_that_stays_removed(open_app):
    def prepare(app):
        app.program.phase = "removed"

    app = open_app(prepare=prepare)
    app.click("Add this computer again")
    app.click("Back")
    app.title("Hello, this is Mytopus")
    app.click("Back")
    app.title("This computer was removed")
    app.has_focus("This computer was removed")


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


def open_nobody(app):
    app.go("#/agents/nobody")


def lock(app):
    app.becomes("locked")


@pytest.mark.parametrize(
    ("change", "title", "art"),
    [(open_nobody, "This agent is not on this computer.", "empty"), (lock, "Mytopus can’t open your brain right now", "worried")],
)
def test_a_late_drawing_does_not_move_the_text(app, change, title, art):
    late = []
    app.page.route(f"**/art/{art}.svg", lambda route: late.append(route))
    change(app)
    app.title(title)
    app.is_tidy()
    heading = app.page.locator("h1").filter(visible=True).first
    before = heading.bounding_box()
    assert not app.page.evaluate("document.querySelector('.drawing').complete")
    late.pop().continue_()
    app.until("document.querySelector('.drawing').naturalWidth > 0")
    assert heading.bounding_box() == before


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
    # For the tests, Firefox does not write what kind of error it is.
    assert any(("JSHandle" if BROWSER == "firefox" else "TypeError") in line for line in app.console)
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
