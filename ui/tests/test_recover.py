"""Getting the brain back with the recovery kit, and what becomes of the computers that belonged to it."""

import re

import pytest
from playwright.sync_api import expect

from mock.data import GOOGLE_DRIVE
from mock.program import Problem

WHICH = "Which of these computers do you still have?"
MISSING = "Not everything is here yet"
AGENTS = "Which agents should share the memory?"
KEY = "Type in your recovery key"
MINE, GONE, THIS = "I still have it", "It is gone, or I don’t know it", "It is this computer, set up again"
OFFLINE = Problem("offline", "Google Drive can't be reached right now.", "Check your internet connection.")
UNREAD = "Some files in the place of your copy can’t be read yet, so nobody knows what is in them."


def to_key(app, name="New desk"):
    app.button("Use my recovery kit", exact=False).click()
    app.field("Name of this computer").fill(name)
    app.click("Next")
    app.title("Where is your copy?")
    app.click("Next")
    app.title(KEY)


def open_copy(app):
    to_key(app)
    app.field("Recovery key").fill(app.program.key)
    app.click("Next")


def answers(app):
    """What is chosen, one line for each computer."""
    chosen = []
    for group in app.page.get_by_role("group").all():
        ticks = [one for one in group.get_by_role("radio").all() if one.is_checked()]
        chosen.append(ticks[0].evaluate("node => node.labels[0].innerText") if ticks else None)
    return chosen


def test_use_my_recovery_kit(open_app):
    app = open_app("new")
    app.expects("setup.recover_open")
    to_key(app)
    field = app.field("Recovery key")
    app.click("Next")
    app.sees("This is still empty.")
    field.fill("AGE-SECRET-KEY and so on")
    app.click("Next")
    app.sees("This recovery key is not complete.")
    app.has_focus("Recovery key")
    field.fill(app.program.new_key())
    app.click("Next")
    app.sees("This recovery kit does not fit the brain in this place.")

    key = app.program.key
    app.field("Or open the saved file").set_input_files({"name": "holiday.txt", "mimeType": "text/plain", "buffer": b"Sun and sea"})
    app.sees("There is no recovery key in this file.")
    kit = app.program.kit(key)["file_text"].encode()
    app.field("Or open the saved file").set_input_files({"name": "kit.txt", "mimeType": "text/plain", "buffer": kit})
    expect(field).to_have_value(key)
    app.click("Next")

    # Up to here, nothing has changed.
    app.title(WHICH)
    app.has_focus(WHICH)
    assert app.asked("setup.recover_open") == {"key": key, "place": {"type": "folder", "path": GOOGLE_DRIVE}}
    assert app.program.called("setup.recover") == []
    app.answer("Laptop", MINE)
    app.answer("Desktop", GONE)
    app.click("Next")
    app.title(AGENTS)
    assert app.asked("setup.recover") == {"computer_name": "New desk", "remove": ["old-2"]}
    app.news("Desktop is shut out.")
    app.is_nowhere(key)

    # The password is changed somewhere else, so the last page says it once more.
    app.click("Not now")
    app.title("Your shared memory is ready")
    app.sees("Don’t forget to change a password.", "The computer that you shut out still knows it.")


def test_the_key_in_groups(open_app):
    """Typed from paper: groups, line breaks and small letters are no problem."""
    app = open_app("new")
    to_key(app)
    key = app.program.key
    app.field("Recovery key").fill("\n".join(app.program.kit(key)["groups"]).lower())
    app.click("Next")
    app.title(WHICH)
    assert app.asked("setup.recover_open")["key"] == key


# ---- the old computers ----


def test_no_answer_is_chosen_before(open_app):
    """Somebody in a hurry could otherwise leave a stolen computer in the brain."""
    app = open_app("new")
    open_copy(app)
    app.title(WHICH)
    assert answers(app) == [None, None]
    expect(app.page.get_by_role("group", name="Desktop", exact=True)).to_have_accessible_description(re.compile("^Added .+ Last seen 3 hours ago"))
    app.click("Next")
    expect(app.page.get_by_text("Choose an answer.")).to_have_count(2)
    app.answer("Laptop", MINE)
    app.click("Next")
    expect(app.page.get_by_text("Choose an answer.")).to_have_count(1)
    expect(app.page.get_by_role("group", name="Desktop", exact=True).get_by_label(MINE)).to_be_focused()
    assert app.program.called("setup.recover") == []


def test_what_to_do_about_a_computer_that_somebody_else_could_have(open_app):
    app = open_app("new")
    open_copy(app)
    app.answer("Laptop", MINE)
    app.answer("Desktop", THIS)
    app.misses("Could somebody else have it now?")
    app.answer("Desktop", GONE)
    app.sees("Could somebody else have it now?", "Then first change the password of the place where your copy is")
    app.answer("Desktop", MINE)
    app.misses("Could somebody else have it now?")
    app.click("Next")
    app.title(AGENTS)
    assert app.asked("setup.recover")["remove"] == []
    app.misses("is shut out.")


def test_the_same_computer_after_a_new_start(open_app):
    """Its old place in the brain is of no use any more, and nobody has to be warned."""
    app = open_app("new")
    open_copy(app)
    app.answer("Laptop", THIS)
    app.answer("Desktop", MINE)
    app.click("Next")
    app.title(AGENTS)
    assert app.asked("setup.recover")["remove"] == ["old-1"]
    app.misses("is shut out.")
    app.click("Not now")
    app.title("Your shared memory is ready")
    app.misses("Don’t forget to change a password.")


def test_one_computer(open_app):
    app = open_app("new")
    app.program.old_computers = app.program.old_computers[:1]
    open_copy(app)
    app.title("Do you still have this computer?")
    assert answers(app) == [None]


def test_no_computer_is_left(open_app):
    """All of them were removed earlier. Then there is nothing to ask."""
    app = open_app("new")
    app.program.old_computers = []
    app.program.old_removed = []
    open_copy(app)
    app.title(AGENTS)
    assert app.asked("setup.recover") == {"computer_name": "New desk", "remove": []}


# ---- others that were removed before ----


def a_thief_was_there(app):
    """Somebody has found the desktop and shut out the laptop with it. The old one was removed long ago by the person."""
    program = app.program
    laptop, desktop = program.old_computers
    laptop.update(removed=True, removed_by={"id": desktop["id"], "name": "Desktop", "at": program.ago(3_600_000)})
    old = program.new_computer("old-9", "Old one", program.ago(9_000_000), removed_by=("old-1", "Laptop", program.ago(8_000_000)))
    program.old_computers, program.old_removed, program.loss = [desktop], [laptop, old], 7


def test_a_thief_has_removed_the_laptop(open_app):
    app = open_app("new", prepare=a_thief_was_there)
    open_copy(app)
    app.title("Do you still have this computer?")
    asked = "It had removed this computer. Do you still have it?"
    app.answer("Desktop", GONE)
    app.sees(asked, "Desktop removed it on")
    app.misses("does not count any more")
    app.tick("Laptop")
    app.sees("What was done after that by whoever removed it does not count any more.", "That is 7 changes.")
    assert app.asked("setup.recover_look") == {"remove": ["old-2"], "back": ["old-1"]}

    # Nobody can be back against somebody who stays.
    app.answer("Desktop", MINE)
    app.misses(asked, "That is 7 changes.")
    expect(app.page.get_by_label("Laptop", exact=True)).to_have_count(0)
    app.answer("Desktop", GONE)
    app.sees("That is 7 changes.")
    app.click("Next")
    app.title(AGENTS)
    assert app.asked("setup.recover") == {"computer_name": "New desk", "remove": ["old-2"], "back": ["old-1"]}


def test_nobody_knows_how_much_is_lost(open_app):
    app = open_app("new", prepare=a_thief_was_there)
    app.program.loss = None
    open_copy(app)
    app.answer("Desktop", GONE)
    app.tick("Laptop")
    app.sees("What was done after that by whoever removed it does not count any more.")
    app.misses("That is")


def test_an_old_one_that_was_removed_by_mistake(open_app):
    app = open_app("new", prepare=a_thief_was_there)
    open_copy(app)
    app.answer("Desktop", MINE)
    app.fold("One computer was removed before").click()
    app.sees("Tick one only if you still have it and did not remove it yourself.", "Laptop removed it on")
    app.tick("Old one")
    app.click("Next")
    app.title(AGENTS)
    assert app.asked("setup.recover") == {"computer_name": "New desk", "remove": [], "back": ["old-9"]}


# ---- a cloud drive that is still copying ----


def test_not_everything_has_arrived(open_app):
    app = open_app("new")
    app.program.missing = [["Desktop", "Laptop"], ["Desktop"], []]
    open_copy(app)
    app.title(MISSING)
    app.sees("Something that these computers have saved is still missing in the place of your copy:")
    names = app.page.locator(".names li")
    expect(names).to_have_text(["Desktop", "Laptop"])
    app.click("Look again")
    app.news("Something is still missing.")
    expect(names).to_have_text(["Desktop"])
    app.sees("Something that this computer has saved is still missing in the place of your copy:")
    app.click("Look again")
    app.title(WHICH)
    first, second, third = app.program.called("setup.recover_open")
    assert first == second == third


def test_files_that_cannot_be_read_yet(open_app):
    """Nobody can say from which computer they are, so there are no names."""
    app = open_app("new")
    app.program.unread = [True, True, False]
    open_copy(app)
    app.title(MISSING)
    app.has_focus(MISSING)
    app.sees(UNREAD, "Is this place a cloud drive? Then it may still be copying.")
    app.misses("Something that")
    expect(app.page.locator(".names")).to_have_count(0)
    app.click("Look again")
    app.news("Something is still missing.")
    app.title(MISSING)
    app.click("Look again")
    app.title(WHICH)
    assert len(app.program.called("setup.recover_open")) == 3


def test_both_at_once(open_app):
    """Names that are known, and files of which nobody knows anything: one page says both."""
    app = open_app("new")
    app.program.missing = [["Desktop"], ["Desktop"], []]
    app.program.unread = [True, False, True]
    names = app.page.locator(".names li")
    open_copy(app)
    app.title(MISSING)
    app.sees("Something that this computer has saved is still missing in the place of your copy:", UNREAD)
    expect(names).to_have_text(["Desktop"])
    app.click("Look again")
    expect(app.page.get_by_text(UNREAD)).to_have_count(0)
    expect(names).to_have_text(["Desktop"])
    app.click("Look again")
    app.sees(UNREAD)
    expect(names).to_have_count(0)


@pytest.mark.parametrize(("missing", "is_unread"), [(["Desktop"], False), ([], True), (["Desktop"], True)])
def test_go_on_without_the_rest(open_app, missing, is_unread):
    app = open_app("new")
    app.program.missing, app.program.unread = [missing], [is_unread]
    open_copy(app)
    app.title(MISSING)
    app.sees("if you say in the next step that one of your computers is gone, what is still missing of it stays out for good.")
    app.click("Go on without it")
    app.title(WHICH)
    assert len(app.program.called("setup.recover_open")) == 1


def test_go_back_while_the_program_looks(open_app):
    """The answer that comes later must not throw the person onto another page."""
    app = open_app("new")
    app.program.missing = [["Desktop"], []]
    open_copy(app)
    app.title(MISSING)
    waiting = []
    app.page.route("**/api/setup.recover_open", waiting.append)
    app.click("Look again")
    app.sees("Your memory is being fetched. This can take a few minutes.")
    # What the person decides on has to be what the program finds now.
    expect(app.button("Go on without it")).to_have_count(0)
    app.click("Back")
    app.title(KEY)
    expect(app.field("Recovery key")).to_have_value(app.program.key)
    waiting[0].continue_()
    app.asked("setup.recover_open", times=2)
    app.settle()
    app.title(KEY)
    app.misses("Your memory is being fetched.")


# ---- when something fails ----


def test_the_copy_cannot_be_reached(open_app):
    app = open_app("new")
    app.expects("setup.recover_open", "setup.recover")
    app.program.errors = {"setup.recover_open": [OFFLINE], "setup.recover": [OFFLINE]}
    open_copy(app)
    app.sees(OFFLINE.body["message"], OFFLINE.body["hint"])
    app.title(KEY)
    app.click("Next")

    # At the end it can fail once more. Then nobody has to answer everything again.
    app.title(WHICH)
    app.answer("Laptop", GONE)
    app.answer("Desktop", MINE)
    app.click("Next")
    app.sees(OFFLINE.body["message"])
    assert answers(app) == [GONE, MINE]
    app.click("Try again")
    app.title(AGENTS)
    first, second = app.program.called("setup.recover")
    assert first == second == {"computer_name": "New desk", "remove": ["old-1"]}


@pytest.mark.parametrize("last", ["the same", "others"])
def test_other_answers_after_an_error(open_app, last):
    """The first try may have arrived all the same. What counts is what the person says in the end."""
    app = open_app("new")
    app.expects("setup.recover")
    app.program.errors["setup.recover"] = [OFFLINE]
    open_copy(app)
    app.answer("Laptop", GONE)
    app.answer("Desktop", MINE)
    app.click("Next")
    app.sees(OFFLINE.body["message"])
    if last == "others":
        app.answer("Laptop", MINE)
        app.answer("Desktop", GONE)
    app.click("Next")
    app.title(AGENTS)
    first, second = (request["remove"] for request in app.program.called("setup.recover"))
    assert (first, second) == (["old-1"], ["old-2"] if last == "others" else ["old-1"])
    app.news("Desktop is shut out." if last == "others" else "Laptop is shut out.")


AGAIN = "Your copy has to be opened once more. Mytopus was started again in the meantime, or a set-up began in a second window."
CHANGED = "Something has changed in your copy since you looked. Open it once more and check the list."


@pytest.mark.parametrize(("code", "why"), [("not_ready", AGAIN), ("not_found", AGAIN), ("changed", CHANGED)])
def test_the_copy_has_to_be_opened_once_more(open_app, code, why):
    app = open_app("new")
    app.expects("setup.recover")
    open_copy(app)
    app.answer("Laptop", MINE)
    app.answer("Desktop", GONE)
    app.program.errors["setup.recover"] = [Problem(code, "This is not as it was shown.", "Enter your recovery key again.")]
    app.click("Next")
    app.title(KEY)
    app.has_focus("Recovery key")
    expect(app.field("Recovery key")).to_have_accessible_description(re.compile(f"^Careful: {re.escape(why)} "))
    expect(app.field("Recovery key")).to_have_value(app.program.key)
    # A computer that was not in the list before is not answered yet.
    one = {**app.program.old_computers[0], "id": "old-3", "name": "Tablet"}
    app.program.old_computers = [*app.program.old_computers, one]
    app.press("Enter")
    app.title(WHICH)
    assert answers(app) == [MINE, GONE, None]
    app.click("Next")
    app.sees("Choose an answer.")
    app.answer("Tablet", GONE)
    app.click("Next")
    app.title(AGENTS)
    assert app.asked("setup.recover", times=2)["remove"] == ["old-2", "old-3"]


def test_the_kit_was_replaced_in_the_meantime(open_app):
    """Somebody made a new one on another computer while this person was thinking."""
    app = open_app("new")
    app.expects("setup.recover")
    open_copy(app)
    app.answer("Laptop", MINE)
    app.answer("Desktop", MINE)
    app.program.errors["setup.recover"] = [Problem("wrong", "This recovery kit does not fit the brain in this place.", "Check whether you have a newer recovery kit, or choose another place.")]
    app.click("Next")
    app.title(KEY)
    app.sees("This recovery kit does not fit the brain in this place.")
    app.has_focus("Recovery key")


def test_the_window_was_closed_in_between(open_app):
    """Nothing has changed then, so everything can begin again."""
    app = open_app("new")
    open_copy(app)
    app.title(WHICH)
    app.answer("Laptop", GONE)
    app.page.reload()
    app.title("Hello, this is Mytopus")
    app.is_nowhere(app.program.key)
    open_copy(app)
    app.title(WHICH)
    assert answers(app) == [None, None]
