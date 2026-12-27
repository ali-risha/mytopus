"""The first start: a new brain, the brain of another computer, and the recovery kit."""

import re

import pytest
from playwright.sync_api import expect

from mock.data import GOOGLE_DRIVE, ONE_DRIVE
from mock.program import EVERYTHING, KEY_START, Problem

CODE = "0123456789ABCDEFGHJKMNPQR"
CODE_IN_GROUPS = "01234-56789-ABCDE-FGHJK-MNPQR"


def begin(app, way, name=None):
    """From the first page to the choice of the place."""
    app.title("Hello, this is Mytopus")
    app.button(way, exact=False).click()
    app.title("What is this computer called?")
    if name:
        app.field("Name of this computer").fill(name)
    app.click("Next")


def order(app, *methods):
    """In which order the program was asked for these."""
    return [method for method, _ in app.program.calls if method in methods]


def prove(app):
    """Show that the kit is saved."""
    app.title("Your recovery kit")
    key = app.program.next_key
    app.click("I have saved it")
    app.field("Type the last 6 letters").fill(key[-6:].lower())
    app.click("Check")
    return key


# ---- a new brain ----


def test_start_new(open_app):
    app = open_app("new")
    app.sees("There is already a brain in Google Drive.")
    app.button("Start new", exact=False).click()

    app.title("What is this computer called?")
    app.has_focus("Name of this computer")
    steps = app.page.get_by_role("list", name="Steps")
    expect(steps.get_by_role("listitem")).to_have_count(6)
    expect(steps.locator("[aria-current=step]")).to_contain_text("This computer")
    name = app.field("Name of this computer")
    expect(name).to_have_value("Sam's laptop")
    name.fill("  ")
    app.click("Next")
    app.sees("This is still empty.")
    app.has_focus("Name of this computer")
    name.fill(" Kitchen ")
    app.press("Enter")

    app.title("Where should your copy be?")
    expect(app.field("OneDrive")).to_be_checked()
    assert app.program.called("setup.create") == []
    app.click("Next")

    app.title("Your recovery kit")
    assert order(app, "copy.check", "setup.create", "copy.set") == ["copy.check", "setup.create", "copy.set"]
    assert app.asked("setup.create") == {"computer_name": "Kitchen"}
    assert app.asked("copy.set") == {"place": {"type": "folder", "path": ONE_DRIVE}}
    app.sees("If all your computers are lost or broken, only this kit can bring your memory back.")
    groups = app.page.get_by_role("list", name="Recovery key").get_by_role("listitem").all_inner_texts()
    key = app.program.next_key
    assert "".join(groups) == key and len(groups) == 11
    expect(app.page.get_by_alt_text("The same key as a picture for a camera")).to_be_visible()

    app.click("I have saved it")
    app.has_focus("Type the last 6 letters")
    expect(app.page.locator(".kit-sheet")).to_have_count(0)
    typed = app.field("Type the last 6 letters")
    app.click("Check")
    app.sees("This is still empty.")
    app.expects("recovery.confirm")
    typed.fill("WRONG1")
    app.press("Enter")
    app.sees("These aren't the last 6 letters. Look at the kit that you saved, not at the screen.")
    app.has_focus("Type the last 6 letters")
    app.click("Show the kit again")
    expect(app.page.locator(".kit-sheet")).to_be_visible()
    app.has_focus("Your recovery kit")
    prove(app)

    app.title("Which agents should share the memory?")
    app.is_nowhere(key)
    app.is_nowhere(key.removeprefix(KEY_START)[6:12])
    expect(app.page.get_by_text("Not found here:")).to_have_text("Not found here: Hermes")
    for agent in ("Claude Code", "Codex"):
        expect(app.field(agent)).to_be_checked()
    app.fold("See what changes in 4 files").first.click()
    app.sees("Your rules and most useful facts, between two marker lines.")
    app.fold("RULES.md").first.click()
    app.sees("- I like short answers with the result first.")
    app.field("Codex").uncheck()
    app.click("Connect one agent")

    app.title("What your agents already know")
    connect = app.asked("agents.connect")
    assert (connect["id"], connect["options"]) == ("claude-code", EVERYTHING)
    assert len(app.program.called("agents.connect")) == 1
    app.fold("One entry stays where it is").click()
    app.sees("There is a password in it, so it stays where it is.")
    app.field("Sam bakes on Sundays").uncheck()
    app.click("Bring in 2 entries")

    app.title("Your shared memory is ready")
    assert app.asked("agents.bring_in") == {"id": "claude-code", "area": "personal", "keys": ["a", "c"], "left": ["b", "f"]}
    app.sees("2 entries were brought in.", app.program.brain_folder)
    app.click("Open Mytopus")
    app.title("Everything is fine")
    app.has_focus("Everything is fine")
    assert app.asked("settings.set") == {"language": "en"}
    assert app.program.computer["name"] == "Kitchen"
    app.is_nowhere(key)


def test_only_on_this_computer(open_app):
    app = open_app("new")
    begin(app, "Start new")
    app.tick("Only on this computer")
    app.click("Next")
    app.title("Your recovery kit")
    assert order(app, "copy.check", "copy.set") == []
    prove(app)
    app.not_now()
    app.title("Your shared memory is ready")
    app.click("Open Mytopus")
    app.title("Everything is fine")
    app.sees("Your brain is only on this computer. If the computer breaks, everything in it is lost.")
    expect(app.link("Choose a place for a copy")).to_be_visible()


def test_back_keeps_what_was_chosen(open_app):
    app = open_app("new")
    begin(app, "Start new", "Attic")
    app.click("Back")
    expect(app.field("Name of this computer")).to_have_value("Attic")
    app.click("Back")
    app.title("Hello, this is Mytopus")
    app.button("Use my recovery kit", exact=False).click()
    expect(app.field("Name of this computer")).to_have_value("Attic")
    app.click("Next")
    app.title("Where is your copy?")
    expect(app.field("Google Drive")).to_be_checked()
    expect(app.field("Only on this computer")).to_have_count(0)


def test_loading_the_page_before_the_kit_is_saved(open_app):
    """Then the brain is there, and the first page asks for the kit until it is saved."""
    app = open_app("new")
    begin(app, "Start new")
    app.click("Next")
    app.title("Your recovery kit")
    app.page.reload()
    app.title("One step is still open")
    app.sees("Your recovery kit is not saved yet.")
    app.link("Save my recovery kit").click()
    app.sees("You don’t have a recovery kit yet. It takes about two minutes.")
    app.click("Show my new kit")
    expect(app.page.locator(".kit-sheet")).to_be_visible()


def test_there_is_a_different_brain(open_app):
    app = open_app("new")
    begin(app, "Start new")
    app.tick("Google Drive")
    app.click("Next")
    expect(app.page.get_by_role("alert")).to_contain_text("There is already a different brain in this place")
    assert app.program.called("setup.create") == []
    app.tick("OneDrive")
    expect(app.page.get_by_role("alert")).to_have_count(0)
    app.tick("Google Drive")
    app.click("Next")
    app.click("Use the brain that is there")
    app.title("Where is your copy?")
    expect(app.field("Google Drive")).to_be_checked()
    app.click("Next")
    app.title("Type in the code")


def test_the_place_does_not_work(open_app):
    """The brain is made once, even if its place needs several tries."""
    app = open_app("new")
    app.expects("copy.set", "setup.create")
    app.program.errors["setup.create"] = [Problem("full", "The disk is full.", "Make some room, then try again.")]
    app.program.errors["copy.set"] = [Problem("offline", "OneDrive can't be reached right now.", "Try again later.")]
    begin(app, "Start new")
    app.click("Next")
    app.sees("The disk is full.", "Make some room, then try again.")
    app.click("Next")
    app.sees("OneDrive can't be reached right now.")
    expect(app.button("Back")).to_have_count(0)
    app.tick("Another folder")
    app.click("Next")
    app.sees("This is still empty.")
    app.has_focus("Path of the folder")
    app.field("Path of the folder").fill("E:\\missing")
    app.click("Next")
    app.sees("This folder doesn't exist.", "Choose another folder.")
    app.field("Path of the folder").fill("E:\\Backup")
    app.click("Next")
    app.title("Your recovery kit")
    assert len(app.program.called("setup.create")) == 2  # the first one failed
    assert app.program.place == {"type": "folder", "path": "E:\\Backup"}


# ---- own servers ----


def own_server(app, kind):
    app.fold("My own server").click()
    app.tick(kind)


def test_a_web_folder(open_app):
    app = open_app("new")
    begin(app, "Start new")
    own_server(app, "Nextcloud or another web folder")
    app.click("Next")
    expect(app.page.locator("[aria-invalid=true]")).to_have_count(3)
    app.has_focus("Address")
    app.field("Address").fill("http://cloud.example/brain")
    app.field("User name").fill("sam")
    app.field("Password").fill("wrong")
    app.click("Next")
    app.sees("Tick this box, or use an address that starts with https://.")
    assert app.program.called("copy.check") == []
    app.tick("Use this address although it is not protected")
    app.click("Next")
    app.sees("The server didn't accept the password.")
    app.field("Password").fill("invented-password")
    app.click("Next")
    app.title("Your recovery kit")
    place = {"type": "webdav", "url": "http://cloud.example/brain", "user": "sam", "http_ok": True}
    assert app.asked("copy.set") == {"place": place, "secret": "invented-password"}
    app.is_nowhere("invented-password")


def test_the_address_is_protected_after_all(open_app):
    """The tick for an unprotected address does not stay behind when the address is a good one."""
    app = open_app("new")
    begin(app, "Start new")
    own_server(app, "Nextcloud or another web folder")
    box = app.field("Use this address although it is not protected")
    app.field("Address").fill("http://cloud.example")
    box.check()
    app.field("Address").fill("https://cloud.example")
    expect(box).to_have_count(0)
    app.field("User name").fill("sam")
    app.field("Password").fill("invented")
    app.click("Next")
    app.title("Your recovery kit")
    assert app.asked("copy.set")["place"]["http_ok"] is False


def test_storage_with_access_keys(open_app):
    app = open_app("new")
    begin(app, "Start new")
    own_server(app, "Online storage with access keys")
    for label, value in [
        ("Address of the storage", "https://s3.example"),
        ("Region", "auto"),
        ("Name of the bucket", "brain"),
        ("Access key", "sam-1"),
        ("Secret key", "invented"),
    ]:
        app.field(label).fill(value)
    app.click("Next")
    app.title("Your recovery kit")
    place = {"type": "s3", "endpoint": "https://s3.example", "region": "auto", "bucket": "brain", "prefix": "", "key_id": "sam-1"}
    assert app.asked("copy.set") == {"place": place, "secret": "invented"}


def test_a_new_ssh_server(open_app):
    """Nothing is made or copied before the person has compared the fingerprint."""
    app = open_app("new")
    begin(app, "Start new")
    own_server(app, "Server with SSH")
    app.field("Server").fill("server.example")
    app.field("Port").fill("70000")
    app.field("User name").fill("sam")
    app.field("Folder on the server").fill("brain")
    app.click("Next")
    app.sees("A port is a number from 1 to 65535.")
    app.has_focus("Port")
    app.field("Port").fill("2222")
    app.click("Next")
    expect(app.dialog.get_by_role("heading")).to_have_text("Is this your server?")
    app.dialog.get_by_role("button", name="Cancel").click()
    expect(app.dialog).to_have_count(0)
    app.title("Where should your copy be?")
    assert order(app, "setup.create", "copy.set") == []

    app.click("Next")
    app.dialog.get_by_role("radio").nth(2).check()
    app.dialog.get_by_role("button", name="I compared it, it is my server").click()
    app.title("Your recovery kit")
    place = {"type": "sftp", "host": "server.example", "port": 2222, "user": "sam", "path": "brain"}
    assert app.asked("copy.check") == {"place": place, "trust": app.program.servers["server.example"][2]["fingerprint"]}
    assert app.asked("copy.set") == {"place": place}
    assert order(app, "copy.check", "setup.create", "copy.set") == ["copy.check"] * 3 + ["setup.create", "copy.set"]


# ---- the brain of another computer ----


def join(app):
    begin(app, "Add this computer", "Desk")
    app.title("Where is your copy?")
    app.click("Next")
    app.title("Type in the code")


WAIT = "In a moment, both computers show a number"
QUESTION = "Do both computers show the same number?"
THEN_THERE = "Now say yes on your other computer as well"
YES = {"yes": True, "check": "048 213"}
NO = {"yes": False}
OFFLINE = Problem("offline", "Google Drive is away for a moment.")


def use_code(app):
    app.field("Code from the other computer").fill(CODE)
    app.click("Next")
    app.title(WAIT)


def ask(open_app, *, is_agreed=False):
    """The page with the number. With `is_agreed`, the person has said yes here, and the other computer has not answered."""
    app = open_app("new")
    app.program.join_after_yes = ["waiting"]
    join(app)
    use_code(app)
    app.title(QUESTION)
    if is_agreed:
        app.click("Yes, the same number")
        app.title(THEN_THERE)
    return app


# The two pages on which the person can stop: whether they have said yes already, and the button.
STOP = pytest.mark.parametrize(("is_agreed", "stop"), [(False, "No, stop"), (True, "Stop")], ids=["question", "after the yes"])


def test_add_this_computer(open_app):
    app = open_app("new")
    # Right after the yes, the program can still ask for a moment.
    app.program.join_after_yes = ["asking", "waiting", "ready"]
    join(app)
    field = app.field("Code from the other computer")
    app.click("Next")
    app.sees("The code has 25 letters and digits. Here are 0.")
    field.fill("0123-4567")
    app.press("Enter")
    app.sees("The code has 25 letters and digits. Here are 8.")
    app.has_focus("Code from the other computer")
    assert app.program.called("setup.join_start") == []

    # O, I and L are easily mixed up with 0 and 1.
    field.fill(CODE_IN_GROUPS.lower().replace("0", "o", 1).replace("1", "l", 1).replace("-", " "))
    app.click("Next")
    app.title(WAIT)
    app.has_focus(WAIT)
    place = {"type": "folder", "path": GOOGLE_DRIVE}
    assert app.asked("setup.join_start") == {"code": CODE_IN_GROUPS, "place": place, "computer_name": "Desk"}
    app.is_nowhere(CODE_IN_GROUPS)
    app.is_nowhere(CODE)

    app.title(QUESTION)
    app.has_focus(QUESTION)
    expect(app.page.locator("h1:focus")).to_have_accessible_description("0 4 8, 2 1 3")
    app.page.keyboard.press("Enter")
    app.page.keyboard.press("Enter")
    app.sees("048 213", "Look at your other computer. If it shows the same number, say yes here and there.")
    assert app.program.called("setup.join_answer") == []
    asked = len(app.program.called("setup.join_status"))
    app.click("Yes, the same number")
    app.title(THEN_THERE)
    app.has_focus(THEN_THERE)
    app.sees("048 213", "Waiting for the other computer …")
    assert app.asked("setup.join_answer") == {"yes": True, "check": "048 213"}
    app.asked("setup.join_status", times=asked + 2)
    app.title(THEN_THERE)
    app.title("Which agents should share the memory?")
    app.not_now()
    app.click("Open Mytopus")
    app.title("Everything is fine")
    app.misses("Your recovery kit is not saved yet.")


def was_not_added(app):
    """Says what to do on the other computer, whatever happened there. Then the person can try again with a new code."""
    app.title("This computer was not added")
    app.has_focus("This computer was not added")
    app.misses(app.program.number)
    app.sees("Maybe somebody else has seen your code. Now go to your other computer:")
    app.sees("If it still asks, press “No, stop”.", "If you have already said yes there, remove the computer that was added.")
    app.click("Type in the new code")
    app.title("Type in the code")
    app.has_focus("Code from the other computer")
    expect(app.field("Code from the other computer")).to_have_value("")
    app.misses("This code does not work any more.")


@STOP
def test_stop(open_app, is_agreed, stop):
    """Because the other computer shows another number, or because it does not ask at all."""
    app = ask(open_app, is_agreed=is_agreed)
    answers = app.hold("setup.join_answer")
    app.click(stop)
    # Nobody knows yet how it ends.
    app.sees("Stopping …")
    app.title(THEN_THERE if is_agreed else QUESTION)
    app.misses("This computer was not added", "Waiting for the other computer …")
    answers.let_go()
    was_not_added(app)
    assert app.program.called("setup.join_answer") == ([YES, NO] if is_agreed else [NO])
    use_code(app)


@pytest.mark.parametrize("answer", ["Yes, the same number", "No, stop"])
def test_nothing_else_is_asked_meanwhile(open_app, answer):
    """Each question to the program is also a step into the brain. The person may have just said no."""
    app = open_app("new")
    app.program.join_answers = ["asking"]
    join(app)
    use_code(app)
    app.hold_the_clock()
    app.title(QUESTION)
    app.page.clock.run_for(1000)
    answers = app.hold("setup.join_answer")
    app.click(answer)
    answers.wait_for(1)
    asked = len(app.program.called("setup.join_status"))
    app.page.clock.run_for(10_000)
    app.settle()
    assert len(app.program.called("setup.join_status")) == asked


@STOP
def test_a_no_that_does_not_arrive(open_app, is_agreed, stop):
    app = ask(open_app, is_agreed=is_agreed)
    app.expects("setup.join_answer")
    app.hold_the_clock()
    app.program.errors["setup.join_answer"] = [OFFLINE]
    app.click(stop)
    app.sees("Google Drive is away for a moment.")
    app.title(THEN_THERE if is_agreed else QUESTION)
    app.misses("This computer was not added", "Stopping …", "Waiting for the other computer …")
    # The person does not want to go on, so there are no more questions either.
    asked = len(app.program.called("setup.join_status"))
    app.page.clock.run_for(10_000)
    app.settle()
    assert len(app.program.called("setup.join_status")) == asked
    app.click(stop)
    was_not_added(app)


@STOP
def test_a_no_that_comes_too_late(open_app, is_agreed, stop):
    """The program has just moved in, and the page does not know it yet."""
    app = ask(open_app, is_agreed=is_agreed)
    app.expects("setup.join_answer")
    status = app.hold("setup.join_status")
    app.program.join_left = ["ready"]
    app.program.call("setup.join_status", {})
    app.click(stop)
    app.title("This computer was already added")
    app.has_focus("This computer was already added")
    app.sees("Your other computer had let it in a moment before you stopped.")
    app.sees("If you don’t want that, go to “Computers” on your other computer and remove this one there.")
    app.misses("This computer was not added", app.program.number)
    status.let_go()

    # It is a part of the brain now, so the set-up goes on.
    app.click("Next")
    app.title("Which agents should share the memory?")
    app.not_now()
    app.click("Open Mytopus")
    app.title("Everything is fine")


def test_there_is_nothing_to_stop_any_more(open_app):
    """For example, because a set-up has begun in a second window. The person still gets out of here."""
    app = ask(open_app)
    app.expects("setup.join_answer", "setup.join_status")
    app.program.joining = None
    app.click("No, stop")
    was_not_added(app)


@pytest.mark.parametrize("before", [[], ["asking"]], ids=["somebody was faster", "no on the other computer"])
def test_the_other_computer_does_not_agree(open_app, before):
    app = open_app("new")
    app.program.join_answers = [*before, "refused"]
    join(app)
    use_code(app)
    was_not_added(app)
    assert app.program.called("setup.join_answer") == []


@pytest.mark.parametrize("then", ["Yes, the same number", "No, stop"])
def test_a_yes_that_does_not_arrive(open_app, then):
    app = ask(open_app)
    app.expects("setup.join_answer")
    app.program.errors["setup.join_answer"] = [Problem("busy", "Another program is setting up Mytopus.", "Close it, then try again.")]
    app.click("Yes, the same number")
    app.sees("Another program is setting up Mytopus.")
    app.title(QUESTION)
    app.click(then)
    if then == "No, stop":
        was_not_added(app)
    else:
        app.title(THEN_THERE)


@pytest.mark.parametrize("arrives_first", ["yes", "no"])
@pytest.mark.parametrize("answered_first", ["yes", "no"])
def test_a_no_after_a_yes(open_app, arrives_first, answered_first):
    """They can overtake each other, on the way to the program and back."""
    app = ask(open_app)
    app.expects("setup.join_answer")
    answers = app.hold("setup.join_answer")
    app.click("Yes, the same number")
    app.sees("One moment … You can still say no.")
    app.click("No, stop")
    answers.wait_for(2)
    for number in sorted((0, 1), reverse=arrives_first == "no"):
        answers.arrive(number)
    if answered_first == "yes":
        answers.answer(0)
        # The page has heard it now, but this is not what the person has said last.
        expect(app.button("Yes, the same number")).not_to_have_attribute("aria-busy", "true")
        app.sees("Stopping …")
        app.title(QUESTION)
    answers.answer(1)
    app.title("This computer was not added")
    if answered_first == "no":
        answers.answer(0)
        app.settle()
    was_not_added(app)


@pytest.mark.parametrize("is_agreed", [False, True])
def test_closing_the_window_is_a_no(open_app, is_agreed):
    """Nothing goes on here without the window. So the other computer has to know that nobody comes any more."""
    app = ask(open_app, is_agreed=is_agreed)
    app.page.reload()
    app.title("Hello, this is Mytopus")
    assert app.asked("setup.join_answer", times=2 if is_agreed else 1) == NO
    assert app.program.call("setup.join_status", {}) == {"state": "refused", "check": None}


def test_a_code_that_is_too_old(open_app):
    app = open_app("new")
    app.program.join_answers = ["expired"]
    join(app)
    use_code(app)
    text = "This code does not work any more. Show a new code on the other computer and try again."
    app.title("Type in the code")
    field = app.field("Code from the other computer")
    expect(field).to_have_value("")
    expect(field).to_be_focused()
    expect(field).to_have_accessible_description(re.compile(f"{re.escape(text)}$"))


def test_wrong_code_and_no_connection(open_app):
    app = open_app("new")
    app.expects("setup.join_start", "setup.join_status")
    app.program.errors["setup.join_start"] = [Problem("wrong", "This code has a typing mistake.", "Compare it."), Problem("offline", "Google Drive can't be reached.")]
    app.program.errors["setup.join_status"] = [Problem("offline", "Google Drive is away for a moment.")]
    join(app)
    app.field("Code from the other computer").fill(CODE)
    app.click("Next")
    app.sees("This code has a typing mistake. Compare it.")
    app.has_focus("Code from the other computer")
    app.click("Next")
    app.sees("Google Drive can't be reached.")
    app.click("Next")
    app.title(WAIT)
    app.sees("Google Drive is away for a moment.")
    app.title(QUESTION)
    app.misses("Google Drive is away for a moment.")


def test_stop_waiting(open_app):
    app = open_app("new")
    app.program.join_answers = ["waiting"]
    join(app)
    use_code(app)
    app.click("Cancel")
    app.title("Type in the code")
    # Now it does not work a second time.
    app.sees("This code does not work any more.", "Show a new code on the other computer and try again.")
    assert app.asked("setup.join_answer") == NO
    app.click("Back")
    app.title("Where is your copy?")


def test_an_old_no_does_not_end_the_next_try(open_app):
    app = open_app("new")
    app.program.join_answers = ["waiting"]
    join(app)
    use_code(app)
    answers = app.hold("setup.join_answer")
    app.click("Cancel")
    app.title("Type in the code")
    answers.wait_for(1)
    app.field("Code from the other computer").fill(CODE)
    app.click("Next")
    app.settle()
    assert len(app.program.called("setup.join_start")) == 1
    app.program.join_answers = ["waiting", "asking"]
    answers.let_go()
    app.title(WAIT)
    app.title(QUESTION)


def test_no_brain_in_this_place(open_app):
    app = open_app("new")
    begin(app, "Add this computer")
    app.tick("OneDrive")
    app.click("Next")
    expect(app.page.get_by_role("alert")).to_contain_text("There is no brain in this place")
    app.title("Where is your copy?")
    app.tick("Google Drive")
    app.click("Next")
    app.title("Type in the code")


def test_no_drive_has_a_brain(open_app):
    def prepare(app):
        app.program.suggestions = []
        app.program.brains["E:\\Brain"] = "other"

    app = open_app("new", prepare=prepare)
    begin(app, "Add this computer")
    app.sees("No brain was found in the cloud drives of this computer.")
    expect(app.field("Another folder")).to_be_checked()
    app.field("Path of the folder").fill("E:\\Brain")
    app.click("Next")
    app.title("Type in the code")


# ---- type at once, without a click into the field ----


def type_and_return(app, text):
    app.page.keyboard.type(text)
    app.press("Enter")


def test_type_the_name_and_the_letters_at_once(open_app):
    app = open_app("new")
    app.button("Start new", exact=False).click()
    app.title("What is this computer called?")
    expect(app.field("Name of this computer")).to_have_accessible_description(
        "What is this computer called? With a name, you can tell your computers apart later."
    )
    type_and_return(app, "Kitchen")  # instead of the name that is there
    app.title("Where should your copy be?")
    app.tick("Only on this computer")
    app.press("Enter")
    app.title("Your recovery kit")
    app.click("I have saved it")
    expect(app.field("Type the last 6 letters")).to_have_accessible_description(
        "Is it really saved? Open the kit that you saved, on paper, in the file or in your password manager, and look there."
    )
    type_and_return(app, app.program.next_key[-6:])
    app.title("Which agents should share the memory?")
    assert app.asked("setup.create") == {"computer_name": "Kitchen"}


def test_type_the_code_at_once(open_app):
    app = open_app("new")
    join(app)
    expect(app.field("Code from the other computer")).to_have_accessible_description(re.compile("^Type in the code Open Mytopus on your other computer."))
    type_and_return(app, "0123")
    app.sees("The code has 25 letters and digits. Here are 4.")
    # Now only what is wrong is read out, the rest is known.
    expect(app.field("Code from the other computer")).to_have_accessible_description("The code has 25 letters and digits. Here are 4.")
    app.press("Control+a")
    type_and_return(app, CODE)
    app.title(WAIT)


def test_type_the_key_at_once(open_app):
    """In the groups and lines of the paper. Return goes on as soon as the key is complete."""
    app = open_app("new")
    begin(app, "Use my recovery kit")
    app.click("Next")
    app.title("Type in your recovery key")
    expect(app.field("Recovery key")).to_have_accessible_description(re.compile("^Type in your recovery key It is in the recovery kit that you saved"))
    groups = app.program.kit(app.program.key)["groups"]
    for start in range(0, len(groups), 4):
        assert app.program.called("setup.recover_open") == []
        type_and_return(app, " ".join(groups[start : start + 4]))
    app.title("Which of these computers do you still have?")
    assert app.asked("setup.recover_open")["key"] == app.program.key


@pytest.mark.parametrize("options", [{"is_mobile": True, "has_touch": True, "width": 390, "height": 760}, {"width": 720, "height": 200}], ids=["touch", "low"])
def test_the_title_comes_first_if_the_explanation_would_be_hidden(open_app, options):
    """By a keyboard on the screen, or because the field is further down than the window reaches."""
    app = open_app("new", **options)
    app.button("Start new", exact=False).click()
    app.has_focus("What is this computer called?")
    expect(app.page.locator("h1")).to_be_in_viewport()


# ---- agents ----


def to_agents(app):
    begin(app, "Start new")
    app.tick("Only on this computer")
    app.click("Next")
    prove(app)
    app.title("Which agents should share the memory?")


def test_an_agent_that_does_not_connect(open_app):
    """The others are connected all the same, and the person can try again or go on."""
    app = open_app("new")
    app.expects("agents.connect")
    app.program.connect_notes = ["Start the agent again, so that it finds its new tools."]
    app.program.errors["agents.connect"] = [Problem("changed", "The files of this agent changed in the meantime.", "Look at the changes again.")]
    to_agents(app)
    app.click("Connect 2 agents")
    app.sees("The files of this agent changed in the meantime.")
    expect(app.page.locator(".connected")).to_contain_text("Codex")
    assert len(app.program.called("agents.preview")) == 3
    app.click("Connect one agent")
    app.title("What your agents already know")
    expect(app.page.get_by_role("heading", name="Claude Code")).to_be_visible()
    app.click("Skip this")
    app.title("Your shared memory is ready")
    expect(app.page.get_by_text("Start the agent again, so that it finds its new tools.")).to_have_count(2)
    assert app.program.called("agents.bring_in") == []


def test_whether_an_agent_may_use_mytopus_without_asking(open_app):
    """The person sees it before the first connection. A choice from before stays as it is."""

    def prepare(app):
        codex = next(one for one in app.program.agents if one["id"] == "codex")
        codex.update(connected=True, options={**EVERYTHING, "unasked": False})
        next(one for one in app.program.agents if one["id"] == "general")["installed"] = True

    app = open_app("new", prepare=prepare)
    to_agents(app)
    label = "Use Mytopus without asking: {}"
    expect(app.field(label.format("Claude Code"))).to_be_checked()
    expect(app.field(label.format("Codex"))).not_to_be_checked()
    app.sees("This is only about Mytopus: for everything else, the agent asks you as before.")
    expect(app.field(label.format("Other agents"))).to_have_count(0)
    app.program.slow["agents.preview"] = 0.5
    app.field(label.format("Claude Code")).uncheck()
    # What the button does is always what the page shows.
    expect(app.button("Connect", exact=True)).to_be_disabled()
    app.click("Connect 2 agents")
    app.title("What your agents already know")
    sent = {request["id"]: request["options"] for request in app.program.called("agents.connect")}
    assert sent == dict.fromkeys(("claude-code", "codex"), {**EVERYTHING, "unasked": False})


def test_an_agent_with_unreadable_files(open_app):
    app = open_app("new")
    app.expects("agents.preview")
    app.program.errors["agents.preview"] = [Problem("agent_file", "The settings of this agent can't be read.", "Open its settings file and look for the mistake.")]
    to_agents(app)
    app.sees("The settings of this agent can't be read.")
    broken = app.page.locator(".agent-rows > li").filter(has_text="can't be read")
    expect(broken.get_by_role("checkbox")).to_be_disabled()
    app.click("Connect one agent")
    app.title("What your agents already know")


def test_the_folder_for_other_agents(open_app):
    """It is offered when it is there, but only the person knows whether it is of any use."""

    def prepare(app):
        next(one for one in app.program.agents if one["id"] == "general")["installed"] = True

    app = open_app("new", prepare=prepare)
    to_agents(app)
    app.sees("It only helps if they read the folder .agents in your home folder.")
    expect(app.field("Other agents")).not_to_be_checked()
    expect(app.button("Connect 2 agents")).to_be_enabled()
    app.tick("Other agents")
    app.click("Connect 3 agents")
    app.title("What your agents already know")
    assert [request["id"] for request in app.program.called("agents.connect")] == ["claude-code", "codex", "general"]


def test_good_to_know_about_the_agents(open_app):
    """What to do after connecting is said at the end, and only about the agents that were connected."""
    app = open_app("new")
    to_agents(app)
    app.field("Claude Code").uncheck()
    app.click("Connect one agent")
    app.click("Skip this")
    app.title("Your shared memory is ready")
    app.sees("Codex asks once whether you trust the start note.")
    expect(app.page.locator(".note.info")).to_have_count(1)


def test_no_agents_on_this_computer(open_app):
    def prepare(app):
        for agent in app.program.agents:
            agent["installed"] = False

    app = open_app("new", prepare=prepare)
    begin(app, "Start new")
    app.tick("Only on this computer")
    app.click("Next")
    prove(app)
    app.sees("No agents were found on this computer. When you install one later, you can connect it then.")
    app.click("Next")
    app.title("Your shared memory is ready")


def test_things_that_were_left_out(open_app):
    app = open_app("new")
    to_agents(app)
    app.click("Connect 2 agents")
    app.title("What your agents already know")
    expect(app.button("Bring in 4 entries")).to_be_enabled()
    # In the meantime another computer brought in the same thing.
    app.program.known["claude-code"][0]["known"] = True
    app.click("Bring in 4 entries")
    app.sees("3 entries were brought in.")
    app.fold("One entry was left out").click()
    app.sees("Answer in English", "It was already here.")


def test_something_odd_that_an_agent_knows(open_app):
    """It is only brought in if the person wants it. Then the last page leads to what waits."""
    app = open_app("new")
    to_agents(app)
    app.click("Connect 2 agents")
    app.title("What your agents already know")
    app.sees("One entry looks odd", "get-tools.sh: This text downloads a program from the internet and starts it.")
    app.tick("Tidy up photos")
    app.click("Bring in 5 entries")
    app.title("Your shared memory is ready")
    app.sees("5 entries were brought in.", "One entry waits for your OK")
    app.click("Look at it now")
    app.title("Waiting for your OK")
    app.has_focus("Waiting for your OK")
    app.sees("Tidy up photos")
    assert app.asked("settings.set") == {"language": "en"}
    app.go("#/")
    app.title("One thing waits for your OK")


def test_bring_in_nothing_at_all(open_app):
    """Every agent that was on the page is looked at then, also the ones without any tick."""
    app = open_app("new")
    to_agents(app)
    app.click("Connect 2 agents")
    app.title("What your agents already know")
    app.click("Take away all ticks")
    app.field("The website uses pnpm").uncheck()
    app.click("Bring in nothing")
    app.title("Your shared memory is ready")
    app.sees("Nothing was brought in.", "From now on, Mytopus keeps looking for what is new.")
    assert app.program.called("agents.bring_in") == [
        {"id": "claude-code", "area": "personal", "keys": [], "left": ["a", "b", "c", "f"]},
        {"id": "codex", "area": "personal", "keys": [], "left": ["e"]},
    ]
    app.click("Open Settings")
    app.title("Settings")
    app.has_focus("Settings")


def test_agents_that_know_nothing_yet(open_app):
    """There is nothing to choose, but from now on Mytopus may look for what is new."""

    def prepare(app):
        app.program.known = {}

    app = open_app("new", prepare=prepare)
    to_agents(app)
    app.click("Connect 2 agents")
    app.sees("There is nothing new here.")
    app.click("Next")
    app.title("Your shared memory is ready")
    assert [request["id"] for request in app.program.called("agents.bring_in")] == ["claude-code", "codex"]


def test_an_agent_that_could_not_be_looked_at(open_app):
    """Nobody has seen what it knows, so nothing is decided about it."""
    app = open_app("new")
    app.expects("agents.look")
    app.program.errors["agents.look"] = [Problem("agent_file", "A file of this agent can't be read.")]
    to_agents(app)
    app.click("Connect 2 agents")
    app.sees("A file of this agent can't be read.")
    app.button("Bring in", exact=False).click()
    app.title("Your shared memory is ready")
    assert len(app.program.called("agents.bring_in")) == 1


def test_one_agent_does_not_give_away_what_it_knows(open_app):
    """What the others know is there already. The person can try again, and the last page counts everything."""
    app = open_app("new")
    app.expects("agents.bring_in")
    bring_in = app.program.do_agents_bring_in
    failures = [Problem("agent_file", "A file of Codex can't be read.", "Close Codex, then try again.")]

    def once(id, area, keys, left):
        if id == "codex" and failures:
            raise failures.pop()
        return bring_in(id, area, keys, left)

    app.program.do_agents_bring_in = once
    to_agents(app)
    app.click("Connect 2 agents")
    app.title("What your agents already know")
    app.click("Bring in 4 entries")
    app.news("A file of Codex can't be read.")
    app.click("Bring in one entry")
    app.title("Your shared memory is ready")
    app.sees("4 entries were brought in.")
    # Claude Code was done after the first try.
    assert [request["id"] for request in app.program.called("agents.bring_in")] == ["claude-code", "codex", "codex"]


def test_a_computer_without_password_store(open_app):
    def prepare(app):
        app.program.keychain = "file"

    app = open_app("new", prepare=prepare)
    app.button("Start new", exact=False).click()
    app.sees("This computer has no password store.", "So the keys of your brain are kept in a file that only you can read.")
