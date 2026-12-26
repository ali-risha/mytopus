"""Questions of the app before something happens. Nobody may answer one by accident."""

import pytest
from playwright.sync_api import expect

from tour import ADD_THIS, CODE, TOUR

QUESTION = "Do both computers show the same number?"
# The stop where the question is, the button that says yes, and what the program is asked then.
QUESTIONS = [
    ("memory, move", "Move", "items.move"),
    ("memory, erase", "Erase for good", "items.erase"),
    ("chats, erase", "Erase for good", "chats.erase"),
    ("areas, delete", "Delete the area", "areas.delete"),
    ("computers, remove", "Remove it", "computers.remove"),
    ("settings, another key", "I compared it, it is my server", "copy.check"),
    ("removed, the agents", "Take it out", "agents.disconnect_all"),
]


@pytest.mark.parametrize(("name", "yes", "method"), QUESTIONS, ids=[name for name, _, _ in QUESTIONS])
def test_a_double_click_does_not_answer(open_app, name, yes, method):
    """The second half of it can come down on a button of the dialog that the first half has opened."""
    stop = next(stop for stop in TOUR if stop.name == name)
    app = open_app(stop.scene, prepare=stop.prepare)
    app.hold_the_clock()
    if stop.path:
        app.go(stop.path)
    for step in stop.steps:
        step(app)
    before = len(app.program.called(method))
    for label in (yes, "Cancel"):
        app.dialog.get_by_role("button", name=label, exact=True).click(force=True)
        app.settle()
        expect(app.dialog).to_have_count(1)
    assert len(app.program.called(method)) == before
    app.page.clock.run_for(1000)
    app.dialog.get_by_role("button", name=yes, exact=True).click()
    app.asked(method, times=before + 1)
    expect(app.dialog).to_have_count(0)


def ask_for(app, *names):
    """The computers that use the code, one after the other. No time passes any more, only with `app.page.clock`."""
    app.program.add_answers = [("asking", name) for name in names]
    app.click("Show the code")
    app.title("Code for the other computer")
    app.hold_the_clock()
    app.page.clock.run_for(2000)
    app.title(QUESTION)
    app.sees(names[0])


def test_the_question_about_a_computer(open_app):
    """It appears by itself, maybe just when the person clicks on something else there."""
    app = open_app(path="#/computers/add")
    ask_for(app, "New laptop")
    for label in ("Yes, let it in", "No, stop"):
        app.button(label).click(force=True)
    app.settle()
    app.title(QUESTION)
    assert app.program.called("computers.add_answer") == []
    app.page.clock.run_for(1000)
    app.click("Yes, let it in")
    assert app.asked("computers.add_answer") == {"yes": True, "check": app.program.number}


def test_the_same_question_on_the_new_computer(open_app):
    app = open_app("new")
    app.program.join_answers = ["asking"]
    for step in ADD_THIS:
        step(app)
    app.field("Code from the other computer").fill(CODE)
    app.click("Next")
    app.title("In a moment, both computers show a number")
    app.hold_the_clock()
    app.page.clock.run_for(2000)
    app.title(QUESTION)
    for label in ("Yes, the same number", "No, stop"):
        app.button(label).click(force=True)
    app.settle()
    assert app.program.called("setup.join_answer") == []
    app.page.clock.run_for(1000)
    app.click("Yes, the same number")
    app.title("Now say yes on your other computer as well")


def test_the_question_is_about_one_computer(open_app):
    """If another name comes in, nobody can say yes to it by a click that was meant for the first one."""
    app = open_app(path="#/computers/add")
    ask_for(app, "New laptop", "Somebody else")
    app.page.clock.run_for(1000)
    expect(app.button("Yes, let it in")).to_be_enabled()
    app.page.clock.run_for(1000)
    app.sees("Somebody else")
    app.has_focus(QUESTION)
    expect(app.button("Yes, let it in")).to_be_disabled()
