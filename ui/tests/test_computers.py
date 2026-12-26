"""Computers and recovery: add one, remove one, a new recovery kit, and the test of a kit."""

import re

import pytest
from playwright.sync_api import expect

from mock.data import CONTESTED, quarrel
from mock.program import KEY_START, Problem
from window import in_the_background


@pytest.fixture
def computers(open_app):
    app = open_app(path="#/computers")
    app.title("Computers and recovery")
    return app


def card(app, name):
    return app.page.locator(".card").filter(has=app.page.get_by_role("heading", name=re.compile(f"^{name}")))


def test_list(computers):
    expect(computers.page.locator(".computer")).to_have_count(2)
    expect(card(computers, "Laptop")).to_contain_text("This computer")
    expect(card(computers, "Desktop")).to_contain_text("Last seen 3 hours ago")
    expect(computers.button("Remove: Laptop")).to_have_count(0)
    computers.fold("One removed computer").click()
    computers.sees("Old laptop", "Laptop removed it on")


def test_remove(computers):
    computers.click("Remove: Desktop")
    expect(computers.dialog).to_contain_text("Desktop gets nothing new any more, and nothing new is taken from it.")
    expect(computers.dialog).to_contain_text("What is already on it stays there.")
    expect(computers.dialog).to_contain_text("Then first change the password of the place where your copy is")
    for text in ("It had removed", "It has added", "The recovery kit that works now"):
        expect(computers.dialog).not_to_contain_text(text)
    computers.has_focus("Cancel")
    computers.press("Enter")
    assert computers.program.called("computers.remove") == []
    computers.click("Remove: Desktop")
    computers.click("Remove it")
    computers.news("Desktop is removed.")
    assert computers.asked("computers.remove") == {"id": "computer-2"}
    expect(computers.page.locator(".computer")).to_have_count(1)


def test_nobody_is_removed_in_secret(computers):
    """The program refuses it as long as the other computers would not hear of it."""
    computers.expects("computers.remove")
    hint = "Nothing was changed, because your other computers would not hear of it. Try again later."
    computers.program.errors["computers.remove"] = [Problem("offline", "OneDrive is away for a moment.", hint)]
    computers.click("Remove: Desktop")
    computers.click("Remove it")
    expect(computers.dialog.get_by_role("alert")).to_contain_text(hint)
    computers.click("Remove it")
    computers.news("Desktop is removed.")


def test_the_others_do_not_know_it_yet(computers):
    computers.program.told = False
    computers.click("Remove: Desktop")
    computers.click("Remove it")
    computers.news("Desktop is removed here, but your other computers don’t know it yet. Mytopus goes on trying.")


# ---- computers that have removed each other ----


ADDED = "It has added this computer. If you don’t know it, remove it too."
OUT_TOO = "This computer is then out too:"


@pytest.fixture
def two_out(open_app):
    app = open_app(path="#/computers", prepare=lambda app: quarrel(app.program))
    app.title("Computers and recovery")
    return app


def test_the_person_decides_who_stays(two_out):
    app = two_out
    app.sees(CONTESTED["message"], CONTESTED["hint"])
    expect(app.page.locator(".computer")).to_have_count(4)
    for name, doer in (("Desktop", "Tablet"), ("Tablet", "Desktop")):
        expect(card(app, name)).to_contain_text("Shut out until you decide")
        expect(card(app, name)).to_contain_text(f"{doer} removed it on")
    expect(card(app, "Phone")).not_to_contain_text("Shut out")

    app.click("Remove: Tablet")
    expect(app.dialog).to_contain_text("It had removed another computer. Do you still have that one?")
    expect(app.dialog).to_contain_text(ADDED)
    expect(app.dialog).to_contain_text("The recovery kit that works now was made there on")
    app.tick("Desktop")
    said = app.dialog.get_by_role("status")
    expect(said).to_contain_text("That computer belongs to your brain again. What Tablet did after removing it does not count any more. That is 3 changes.")
    expect(said).to_contain_text(OUT_TOO)
    expect(said.get_by_role("listitem")).to_have_text(["Phone"])
    expect(app.dialog).not_to_contain_text(ADDED)  # that would be the same computer
    app.click("Remove it")
    app.news("Tablet is removed.")
    assert app.asked("computers.remove") == {"id": "computer-4", "back": ["computer-2"]}
    expect(app.page.locator(".computer")).to_have_count(2)
    app.misses("Shut out until you decide", CONTESTED["message"])
    app.fold("3 removed computers").click()
    app.sees("Phone")


def test_an_answer_can_be_taken_back(two_out):
    app = two_out
    app.click("Remove: Tablet")
    app.tick("Desktop")
    expect(app.dialog).to_contain_text(OUT_TOO)
    app.field("Desktop").uncheck()
    expect(app.dialog).to_contain_text(ADDED)
    expect(app.dialog).not_to_contain_text(OUT_TOO)
    app.click("Remove it")
    app.news("Tablet is removed.")
    assert app.asked("computers.remove") == {"id": "computer-4"}


def test_an_older_answer_comes_last(two_out):
    """What the dialog says always belongs to what is ticked."""
    app = two_out
    app.click("Remove: Tablet")
    expect(app.dialog).to_contain_text(ADDED)
    held = app.hold("computers.look")
    app.tick("Desktop")
    held.wait_for(1)
    app.field("Desktop").uncheck()
    held.wait_for(2)
    for number in (0, 1):
        held.arrive(number)
    for number in (1, 0):
        held.answer(number)
        app.page.wait_for_timeout(200)
        expect(app.dialog).to_contain_text(ADDED)
        expect(app.dialog).not_to_contain_text(OUT_TOO)


# ---- add one ----


QUESTION = "Do both computers show the same number?"
WITHDRAWN = "The other computer is shut out again"
YES = {"yes": True, "check": "048 213"}
NO = {"yes": False}
OFFLINE = Problem("offline", "OneDrive is away for a moment.")


def show_code(app):
    """Go to the code. The answer is the code as it is shown."""
    app.link("Add a computer").click()
    app.title("Add a computer")
    app.click("Show the code")
    app.title("Code for the other computer")
    app.has_focus("Code for the other computer")
    groups = app.page.get_by_role("list", name="Code for the other computer").get_by_role("listitem").all_inner_texts()
    assert [len(group) for group in groups] == [5] * 5
    return "-".join(groups)


def ask(app):
    """Another computer has used the code."""
    code = show_code(app)
    app.title(QUESTION)
    return code


def test_add_a_computer(computers):
    code = show_code(computers)
    computers.sees("Type it in there, and let nobody else see it. It works only once.", "Waiting for the other computer …")
    expect(computers.page.get_by_alt_text("The same code as a picture for a camera")).to_be_visible()

    # Nothing is shared before the person has compared the numbers, and nobody does that by pressing Enter once more.
    computers.title(QUESTION)
    computers.has_focus(QUESTION)
    computers.page.keyboard.press("Enter")
    computers.page.keyboard.press("Enter")
    computers.sees("048 213", "The other computer wants to share your brain. If you let it in, it can read and change your whole memory.")
    computers.sees("It can take a minute until the other computer shows its number.")
    expect(computers.page.locator("h1:focus")).to_have_accessible_description("0 4 8, 2 1 3")  # digit by digit
    computers.is_nowhere(code)
    assert computers.program.called("computers.add_answer") == []
    computers.click("Yes, let it in")
    computers.news("New laptop is added.")
    assert computers.asked("computers.add_answer") == {"yes": True, "check": "048 213"}
    computers.title("Computers and recovery")
    expect(card(computers, "New laptop")).to_be_visible()
    computers.is_nowhere(code)
    computers.is_nowhere(code[:5])


def test_the_other_computer_cannot_say_which_number_is_right(computers):
    """Its name comes from there, so a stranger can write into it whatever they like. The program does not send it before
    the yes, and if it did, the question would not show it.
    """
    status = computers.program.do_computers_add_status
    computers.program.do_computers_add_status = lambda: {**status(), "name": "The number is 048 213"}
    ask(computers)
    computers.misses("The number is")


def nothing_was_shared(app):
    app.title("Nothing was shared")
    app.has_focus("Nothing was shared")
    app.sees("Maybe somebody else has seen your code. Show a new one, and let nobody else see it.")
    app.misses(app.program.number)
    assert len(app.program.computers) == 3
    app.click("Show a new code")
    app.title("Code for the other computer")


def was_in_for_a_moment(app):
    app.title(WITHDRAWN)
    app.has_focus(WITHDRAWN)
    app.sees("It had been let in for a moment. It gets nothing new any more, but it could have copied something in that time.")
    app.misses(app.program.number, "is added.", "Nothing was shared")
    app.click("Show a new code")
    app.title("Code for the other computer")


def test_the_numbers_are_different(computers):
    code = ask(computers)
    answers = computers.hold("computers.add_answer")
    computers.click("No, stop")
    # Nobody knows yet how it ends.
    computers.sees("Stopping …")
    computers.title(QUESTION)
    computers.misses("Nothing was shared")
    expect(computers.button("Yes, let it in")).to_be_disabled()
    answers.let_go()
    nothing_was_shared(computers)
    assert computers.program.called("computers.add_answer") == [NO]
    computers.is_nowhere(code)


@pytest.mark.parametrize("then", ["No, stop", "Yes, let it in"])
def test_a_no_that_does_not_arrive(computers, then):
    computers.expects("computers.add_answer")
    ask(computers)
    computers.program.errors["computers.add_answer"] = [OFFLINE]
    computers.click("No, stop")
    computers.sees("OneDrive is away for a moment.")
    computers.title(QUESTION)
    computers.misses("Nothing was shared", "Stopping …")
    computers.click(then)
    if then == "No, stop":
        nothing_was_shared(computers)
    else:
        computers.news("New laptop is added.")


@pytest.mark.parametrize("then", ["No, stop", "Yes, let it in"])
def test_a_yes_that_does_not_arrive(computers, then):
    computers.expects("computers.add_answer")
    ask(computers)
    computers.program.errors["computers.add_answer"] = [OFFLINE]
    computers.click("Yes, let it in")
    computers.sees("OneDrive is away for a moment.")
    computers.title(QUESTION)
    computers.misses("You can still say no.")
    computers.click(then)
    if then == "No, stop":
        nothing_was_shared(computers)
    else:
        computers.news("New laptop is added.")


@pytest.mark.parametrize("answer", ["Yes, let it in", "No, stop"])
def test_nothing_else_is_asked_meanwhile(computers, answer):
    """The answer says how it is then. With another question at the same time, the page could hear and tell it twice."""
    computers.program.add_answers = [("asking", "New laptop")]
    show_code(computers)
    computers.hold_the_clock()
    computers.title(QUESTION)
    computers.page.clock.run_for(1000)
    answers = computers.hold("computers.add_answer")
    computers.click(answer)
    answers.wait_for(1)
    asked = len(computers.program.called("computers.add_status"))
    computers.page.clock.run_for(10_000)
    computers.settle()
    assert len(computers.program.called("computers.add_status")) == asked


def both_on_their_way(app):
    """The person says yes and then no, before the program has answered. The first of the two requests is the yes."""
    answers = app.hold("computers.add_answer")
    app.click("Yes, let it in")
    app.sees("One moment … You can still say no.")
    app.click("No, stop")
    app.sees("Stopping …")
    answers.wait_for(2)
    return answers


@pytest.mark.parametrize("arrives_first", ["yes", "no"])
@pytest.mark.parametrize("answered_first", ["yes", "no"])
def test_a_no_after_a_yes(computers, arrives_first, answered_first):
    """Letting a computer in can take half a minute. Then the two can overtake each other, on the way there and back."""
    computers.expects("computers.add_answer")
    ask(computers)
    answers = both_on_their_way(computers)
    for number in sorted((0, 1), reverse=arrives_first == "no"):
        answers.arrive(number)
    if answered_first == "yes":
        answers.answer(0)
        # The page has heard it now, but this is not what the person has said last.
        expect(computers.button("Yes, let it in")).not_to_have_attribute("aria-busy", "true")
        computers.sees("Stopping …")
        computers.title(QUESTION)
    answers.answer(1)
    end = WITHDRAWN if arrives_first == "yes" else "Nothing was shared"
    computers.title(end)
    if answered_first == "no":
        answers.answer(0)
        computers.settle()
        computers.title(end)
    answers.let_go()
    if arrives_first == "yes":
        was_in_for_a_moment(computers)
    else:
        nothing_was_shared(computers)


def test_a_no_that_fails_after_a_yes_that_works(computers):
    """The other computer is in then. But the person wants it out, so this is no good news."""
    computers.expects("computers.add_answer")
    ask(computers)
    answers = both_on_their_way(computers)
    computers.hold_the_clock()
    answers.arrive(0)
    computers.program.errors["computers.add_answer"] = [OFFLINE]
    answers.arrive(1)
    answers.answer(1)
    answers.answer(0)
    computers.sees("OneDrive is away for a moment.")
    asked = len(computers.program.called("computers.add_status"))
    computers.page.clock.run_for(2000)
    computers.asked("computers.add_status", times=asked + 1)
    computers.settle()
    assert computers.program.call("computers.add_status", {})["state"] == "done"
    computers.title(QUESTION)
    computers.sees("OneDrive is away for a moment.")
    computers.misses("New laptop is added.")
    answers.let_go()
    computers.click("No, stop")
    was_in_for_a_moment(computers)


def test_the_answer_to_a_yes_is_lost(computers):
    """The other computer is in, and this one only hears of it with its next question."""
    computers.expects("computers.add_answer")
    seems_to_fail(computers)
    computers.click("Yes, let it in")
    computers.sees("OneDrive is away for a moment.")
    computers.news("New laptop is added.")
    computers.title("Computers and recovery")
    assert computers.program.called("computers.add_answer") == [YES]


def seems_to_fail(app):
    """The other computer asks. The first answer of the person will arrive, but the program says that something is wrong."""
    ask(app)
    works = app.program.do_computers_add_answer

    def once(**params):
        app.program.do_computers_add_answer = works
        works(**params)
        raise OFFLINE

    app.program.do_computers_add_answer = once


def test_no_on_the_other_computer(computers):
    computers.program.add_answers = [("asking", "New laptop"), ("refused", "New laptop")]
    show_code(computers)
    computers.title(QUESTION)
    nothing_was_shared(computers)
    assert computers.program.called("computers.add_answer") == []


def test_a_yes_counts_for_the_number_on_the_screen(computers):
    """Another number comes in just when the person says yes to the one that they have compared."""
    computers.expects("computers.add_answer")
    show_code(computers)
    computers.title(QUESTION)
    computers.hold_the_clock()
    computers.page.clock.run_for(1000)
    computers.program.number = "777 000"
    computers.click("Yes, let it in")
    computers.sees("This is not the number that is shown now.", "048 213")
    computers.page.clock.run_for(2000)
    computers.sees("777 000", "Compare the numbers on both computers once more.")
    computers.has_focus(QUESTION)
    computers.page.clock.run_for(1000)
    computers.click("Yes, let it in")
    computers.news("New laptop is added.")
    assert computers.asked("computers.add_answer") == {"yes": True, "check": "777 000"}


def test_a_code_that_was_not_used(computers):
    computers.program.add_answers = [("expired", None)]
    code = show_code(computers)
    computers.title("The code does not work any more")
    computers.has_focus("The code does not work any more")
    computers.sees("It was not used in time.")
    computers.is_nowhere(code)
    computers.click("Show a new code")
    computers.title("Code for the other computer")


# ---- somebody goes away ----


def test_leaving_ends_the_code(computers):
    computers.program.add_answers = [("waiting", None)]
    code = show_code(computers)
    computers.asked("computers.add_status")
    computers.page.locator("main").get_by_role("link", name="Cancel").click()
    computers.title("Computers and recovery")
    computers.is_nowhere(code)
    assert computers.asked("computers.add_answer") == NO
    asked = len(computers.program.called("computers.add_status"))
    computers.page.wait_for_timeout(2500)
    assert len(computers.program.called("computers.add_status")) == asked
    computers.misses("Nothing was shared")  # that is what the person wanted


def test_leaving_the_question_is_a_no(computers):
    ask(computers)
    computers.link("Home").click()
    computers.title("4 things wait for your OK")
    assert computers.asked("computers.add_answer") == NO
    computers.settle()
    computers.misses("Nothing was shared")
    assert computers.program.call("computers.add_status", {})["state"] == "refused"


@pytest.mark.parametrize("works", [True, False])
def test_leaving_after_the_yes(computers, works):
    """It stays a yes. But if it fails, nobody is there to say it once more."""
    computers.expects("computers.add_answer")
    ask(computers)
    answers = computers.hold("computers.add_answer")
    computers.click("Yes, let it in")
    answers.wait_for(1)
    computers.link("Home").click()
    computers.title("4 things wait for your OK")
    if not works:
        computers.program.errors["computers.add_answer"] = [OFFLINE]
    answers.let_go()
    if works:
        computers.news("New laptop is added.")
        assert computers.program.called("computers.add_answer") == [YES]
    else:
        computers.news("OneDrive is away for a moment.")
        assert computers.asked("computers.add_answer", times=2) == NO
    computers.title("4 things wait for your OK")


def test_leaving_when_the_other_computer_was_in_after_all(computers):
    computers.expects("computers.add_answer")
    seems_to_fail(computers)
    status = computers.hold("computers.add_status")
    computers.click("Yes, let it in")
    computers.sees("OneDrive is away for a moment.")
    computers.link("Home").click()
    computers.news(WITHDRAWN)
    computers.news("it could have copied something in that time.")
    assert computers.program.called("computers.add_answer") == [YES, NO]
    status.let_go()


def test_leaving_after_a_no_that_fails(computers):
    """Then the app tries it once more by itself."""
    computers.expects("computers.add_answer")
    ask(computers)
    answers = computers.hold("computers.add_answer")
    computers.click("No, stop")
    answers.wait_for(1)
    computers.link("Home").click()
    computers.title("4 things wait for your OK")
    computers.program.errors["computers.add_answer"] = [OFFLINE]
    answers.let_go()
    computers.news("OneDrive is away for a moment.")
    assert computers.asked("computers.add_answer", times=2) == NO


def test_an_old_no_does_not_end_a_new_code(computers):
    ask(computers)
    answers = computers.hold("computers.add_answer")
    computers.link("Home").click()
    computers.title("4 things wait for your OK")
    answers.wait_for(1)
    computers.go("#/computers/add")
    computers.click("Show the code")
    computers.settle()
    assert len(computers.program.called("computers.add_start")) == 1
    answers.let_go()
    computers.title("Code for the other computer")
    computers.title(QUESTION)


def test_closing_the_window_is_a_no(computers):
    window = computers.context.new_page()
    window.goto(computers.server.address)
    window.evaluate("location.hash = '#/computers/add'")
    window.get_by_role("button", name="Show the code").click()
    expect(window.locator("h1")).to_have_text(QUESTION)
    window.close(run_before_unload=True)
    assert computers.asked("computers.add_answer") == NO
    assert computers.program.call("computers.add_status", {})["state"] == "refused"


def test_closing_the_window_after_the_yes(computers):
    """The program goes on without the window, so there is nothing more to say."""
    ask(computers)
    answers = computers.hold("computers.add_answer")
    computers.click("Yes, let it in")
    answers.wait_for(1)
    answers.arrive(0)
    computers.page.reload()
    computers.title("Add a computer")
    computers.settle()
    assert len(answers.requests) == 1
    assert computers.program.called("computers.add_answer") == [YES]
    assert computers.program.call("computers.add_status", {})["state"] == "done"


def test_no_connection_for_a_moment(computers):
    computers.expects("computers.add_status", "computers.add_start", "computers.add_answer")
    away = Problem("offline", "OneDrive is away for a moment.")
    computers.program.errors["computers.add_status"] = [away]
    computers.program.errors["computers.add_start"] = [away]
    computers.program.errors["computers.add_answer"] = [Problem("offline", "OneDrive is away again.")]
    computers.link("Add a computer").click()
    computers.click("Show the code")
    computers.sees("OneDrive is away for a moment.")
    computers.click("Show the code")
    computers.title("Code for the other computer")
    computers.sees("OneDrive is away for a moment.")
    computers.title(QUESTION)
    computers.misses("OneDrive is away for a moment.")
    computers.click("Yes, let it in")
    computers.sees("OneDrive is away again.")
    computers.title(QUESTION)
    computers.click("Yes, let it in")
    computers.news("New laptop is added.")


def test_without_a_place_for_the_copy(open_app):
    def prepare(app):
        app.program.place = None

    app = open_app(path="#/computers/add", prepare=prepare)
    app.sees("Your computers need a place where they meet.")
    expect(app.button("Show the code")).to_have_count(0)
    app.link("Choose a place for a copy").click()
    app.title("Settings")


def test_the_program_says_that_there_is_no_place(open_app):
    """The same, but the page does not know it yet."""
    app = open_app(path="#/computers/add", prepare=in_the_background)
    app.expects("computers.add_start")
    expect(app.button("Show the code")).to_be_visible()
    app.program.place = None
    app.click("Show the code")
    app.sees("There is no shared place for the copy yet.")
    app.link("Choose a place for a copy").click()
    app.title("Settings")


# ---- the recovery kit ----


def new_kit(app):
    app.link("Make a new recovery kit").click()
    app.sees("Your old kit works until the new one is saved and checked. Then it opens nothing any more.")
    app.click("Show my new kit")
    expect(app.page.locator(".kit-sheet")).to_be_visible()
    app.has_focus("Make a new recovery kit")
    return app.program.next_key


def test_new_kit(open_app):
    def prepare(app):
        app.page.add_init_script("window.printed = 0; window.print = () => { window.printed += 1 }")
        app.context.grant_permissions(["clipboard-read", "clipboard-write"], origin=app.server.origin)

    app = open_app(path="#/computers", prepare=prepare)
    old = app.program.key
    key = new_kit(app)
    with app.page.expect_download() as download:
        app.click("Save as a file")
        # At once, because it only stays for some seconds. On a busy computer, the browser can take longer for the file.
        app.news("The kit is saved as a file.")
    assert download.value.suggested_filename == "Mytopus recovery kit.txt"
    assert key in download.value.path().read_text(encoding="utf-8")
    app.click("Print")
    assert app.page.evaluate("window.printed") == 1
    app.click("Copy")
    app.news("Copied. Paste it into your password manager now. When you go on, the clipboard is cleared.")
    assert app.page.evaluate("navigator.clipboard.readText()") == key

    app.expects("recovery.confirm")
    app.click("I have saved it")
    app.news("The key is out of the clipboard again.")
    assert app.page.evaluate("navigator.clipboard.readText()") == ""
    app.field("Type the last 6 letters").fill("ABC123")
    app.click("Check")
    app.sees("These aren't the last 6 letters.")
    assert app.program.key == old
    app.field("Type the last 6 letters").fill(key[-6:])
    app.click("Check")
    app.news("Your recovery kit is saved and checked. Older kits don’t work any more.")
    app.title("Computers and recovery")
    assert app.program.key == key
    app.is_nowhere(key)
    app.is_nowhere(key.removeprefix(KEY_START)[:6])


@pytest.mark.parametrize("is_allowed", [True, False])
def test_a_copied_key_does_not_stay(open_app, is_allowed):
    """Also when the person goes away. A browser can refuse it, for example if another window is in front of it."""

    def prepare(app):
        app.context.grant_permissions(["clipboard-read", "clipboard-write"], origin=app.server.origin)
        app.page.add_init_script(
            """if (navigator.clipboard) {
              const write = navigator.clipboard.writeText.bind(navigator.clipboard);
              navigator.clipboard.writeText = async (text) => {
                if (text === '' && window.mayNotClear) throw new DOMException('Not now', 'NotAllowedError');
                return write(text);
              };
            }"""
        )

    app = open_app(path="#/computers", prepare=prepare)
    key = new_kit(app)
    app.click("Copy")
    app.news("Copied.")
    app.page.evaluate("isAllowed => { window.mayNotClear = !isAllowed }", is_allowed)
    app.link("Home").click()
    if is_allowed:
        app.news("The key is out of the clipboard again.")
    else:
        app.news("The key is still in the clipboard, where other programs can read it. Copy something else now.")
    assert app.page.evaluate("navigator.clipboard.readText()") == ("" if is_allowed else key)


def test_a_new_kit_that_the_copy_does_not_know_yet(computers):
    """Then only the old one opens the copy for now, so nobody may throw it away."""
    computers.program.told = False
    key = new_kit(computers)
    computers.click("I have saved it")
    computers.field("Type the last 6 letters").fill(key[-6:])
    computers.click("Check")
    computers.news("Your recovery kit is saved and checked, but the encrypted copy does not know it yet.")
    computers.news("If you have an older kit, keep it until the copy is up to date again.")
    computers.misses("Older kits don’t work any more.")


def test_a_new_kit_that_is_not_saved(computers):
    """Going away leaves the old kit as it is, and nothing of the new one stays in the page."""
    old = computers.program.key
    key = new_kit(computers)
    computers.link("Home").click()
    computers.title("4 things wait for your OK")
    computers.misses("clipboard")  # nothing was copied, so what the person has in there is left alone
    computers.is_nowhere(key)
    computers.page.go_back()
    computers.title("Make a new recovery kit")
    computers.is_nowhere(key)
    assert computers.program.key == old


COLOURS = """() => [document.documentElement, document.body, document.querySelector('.kit-sheet'), document.querySelector('.key li')]
  .map((node) => getComputedStyle(node))
  .map(({ backgroundColor, color }) => [backgroundColor, color])"""


def test_the_kit_on_paper(open_app):
    """Only the kit, on one sheet, in black on white. Also when the app is dark."""

    def prepare(app):
        app.program.settings["theme"] = "dark"

    app = open_app(path="#/computers", prepare=prepare)
    groups = app.program.kit(new_kit(app))["groups"]
    screen = app.page.evaluate(COLOURS)
    app.page.emulate_media(media="print")
    words = " ".join(app.page.locator("body").inner_text().split())
    text = "With this key you can open your brain on a new computer. Keep it in a safe place and show it to nobody."
    key = re.escape(" ".join(groups))
    assert re.fullmatch(f"Mytopus recovery kit {re.escape(text)} {key} Place of the encrypted copy: OneDrive Made on [^:]+", words)
    expect(app.page.locator("img.qr")).to_be_visible()
    paper = app.page.evaluate(COLOURS)
    assert screen[0] != paper[0]
    assert {ground for ground, _ in paper} <= {"rgb(255, 255, 255)", "rgba(0, 0, 0, 0)"}
    assert {ink for _, ink in paper} == {"rgb(0, 0, 0)", "rgb(51, 51, 51)"}  # black, and a dark grey for the start of the key
    assert len(re.findall(rb"/Type\s*/Page\b", app.page.pdf(format="A5"))) == 1


def test_a_kit_that_works(computers):
    key = computers.program.key
    computers.link("Test a recovery kit").click()
    computers.title("Test a recovery kit")
    computers.has_focus("Recovery key")
    expect(computers.field("Recovery key")).to_have_accessible_description(re.compile("^Test a recovery kit Find out whether a kit that you have still works."))
    computers.click("Test it")
    computers.sees("This is still empty.")
    computers.has_focus("Recovery key")
    computers.page.keyboard.type(" ".join(computers.program.kit(key)["groups"]).lower())
    computers.press("Enter")
    computers.sees("This kit works.", "It has just opened your encrypted copy. Put it back in its safe place.")
    assert computers.asked("recovery.test") == {"key": key}
    computers.is_nowhere(key)


def test_a_kit_without_a_copy(computers):
    """It is the right one, but alone it brings nothing back."""
    computers.program.place = None
    key = computers.program.key
    computers.link("Test a recovery kit").click()
    computers.field("Recovery key").fill(key)
    computers.click("Test it")
    computers.sees("This is the right kit, but there is no copy yet.", "If the computer is lost, the kit alone brings nothing back.")
    computers.misses("This kit works.")
    computers.is_nowhere(key)
    computers.link("Choose a place for a copy").click()
    computers.title("Settings")


def test_a_kit_that_cannot_open_the_copy_now(computers):
    problem = {"code": "offline", "message": "OneDrive can't be reached right now.", "hint": "Check your internet connection."}
    computers.program.kit_problem = problem
    key = computers.program.key
    computers.link("Test a recovery kit").click()
    computers.field("Recovery key").fill(key)
    computers.click("Test it")
    computers.sees("This is the right kit, but it could not open your copy just now.", problem["message"], problem["hint"])
    computers.misses("This kit works.")
    # Nobody has to type so many letters again for the next try.
    expect(computers.field("Recovery key")).to_have_value(key)
    computers.program.kit_problem = None
    computers.click("Test it")
    computers.sees("This kit works.")
    computers.misses("This is the right kit, but")
    computers.is_nowhere(key)


def test_a_kit_that_does_not_work(computers):
    computers.expects("recovery.test")
    computers.link("Test a recovery kit").click()
    computers.field("Recovery key").fill(KEY_START + "ABC")
    computers.click("Test it")
    computers.sees("This recovery key is not complete.")
    computers.has_focus("Recovery key")
    old = computers.program.new_key()
    computers.field("Recovery key").fill(old)
    computers.misses("This recovery key is not complete.")
    computers.click("Test it")
    computers.sees("This kit does not open your brain.", "Compare every group with your kit.")
    computers.link("Make a new recovery kit").click()
    computers.title("Make a new recovery kit")
    computers.is_nowhere(old)


def test_a_kit_that_may_be_too_new_for_this_computer(computers):
    """The others may have made it. So nobody hears that it is an old one, and throws it away."""
    problem = {"code": "changed", "message": "This computer can't read the newest changes.", "hint": "Open Mytopus on your other computers."}
    computers.program.kit_problem = problem
    computers.expects("recovery.test")
    newer = computers.program.new_key()
    computers.link("Test a recovery kit").click()
    computers.field("Recovery key").fill(newer)
    computers.click("Test it")
    computers.sees(problem["message"], problem["hint"])
    computers.misses("This kit does not open your brain.")
    computers.misses("Make a new recovery kit")
    expect(computers.field("Recovery key")).to_have_value(newer)


def test_the_saved_file(computers):
    computers.link("Test a recovery kit").click()
    kit = computers.program.kit(computers.program.key)["file_text"].encode()
    computers.field("Or open the saved file").set_input_files({"name": "kit.txt", "mimeType": "text/plain", "buffer": kit})
    expect(computers.field("Recovery key")).to_have_value(computers.program.key)
    computers.click("Test it")
    computers.sees("This kit works.")
    huge = {"name": "film.txt", "mimeType": "text/plain", "buffer": kit + b" " * 200_000}
    computers.field("Or open the saved file").set_input_files(huge)
    computers.sees("There is no recovery key in this file.")


def test_the_kit_is_not_saved_yet(open_app):
    def prepare(app):
        app.program.kit_saved = False

    app = open_app(path="#/computers", prepare=prepare)
    expect(app.page.locator(".note.warn")).to_contain_text("Your recovery kit is not saved yet.")
    app.link("Make a new recovery kit").click()
    app.sees("You don’t have a recovery kit yet. It takes about two minutes.")
