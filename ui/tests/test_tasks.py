"""Tasks: open, in progress, done."""

import re

import pytest
from playwright.sync_api import expect

from mock.program import Problem, person

EMAIL = "Check the e-mail address in the order form"
HOURS = "Put the opening hours on the contact page"
MENU = "Collect ideas for the winter menu"
PHOTOS = "Make the photos smaller"


@pytest.fixture
def tasks(open_app):
    app = open_app(path="#/tasks")
    app.title("Tasks")
    return app


def lane(app, name):
    return app.page.locator(".lane").filter(has=app.page.get_by_role("heading", name=re.compile(f"^{name} ")))


def card(app, title):
    return app.page.locator(".task").filter(has=app.page.get_by_role("heading", name=title, exact=True))


def test_board(tasks):
    expect(lane(tasks, "Open").locator("h3")).to_have_text([MENU, EMAIL])
    expect(lane(tasks, "In progress").locator("h3")).to_have_text([HOURS])
    expect(lane(tasks, "Done").locator("h3")).to_have_text([PHOTOS])
    expect(card(tasks, HOURS)).to_contain_text(re.compile(r"Codex is working on it until \d\d:\d\d"))
    card(tasks, HOURS).locator("summary").click()
    expect(card(tasks, HOURS)).to_contain_text("Branch: contact-hours")
    expect(card(tasks, HOURS).locator(".paths li")).to_have_text(["src/pages/contact.html", "src/styles/contact.css"])
    expect(tasks.button(f"Edit: {PHOTOS}")).to_have_count(0)


def test_done_and_back(tasks):
    tasks.click(f"Mark as done: {EMAIL}")
    tasks.news(f"Done: {EMAIL}")
    assert tasks.asked("tasks.set") == {"id": tasks.item(EMAIL), "state": "done"}
    expect(lane(tasks, "Done").locator("h3")).to_have_text([EMAIL, PHOTOS])
    tasks.page.locator("#news").get_by_role("button", name="Undo").click()
    expect(lane(tasks, "Open").locator("h3")).to_have_text([EMAIL, MENU])
    tasks.click(f"Open again: {PHOTOS}")
    expect(lane(tasks, "Done")).to_contain_text("Nothing is done yet.")


def test_not_needed(tasks):
    tasks.click(f"Not needed: {MENU}")
    tasks.news(f"Not needed any more: {MENU}")
    expect(lane(tasks, "Done").locator("h3")).to_have_text([MENU, PHOTOS])
    expect(card(tasks, MENU)).to_contain_text("Not needed any more")


def test_take_a_task_away_from_an_agent(tasks):
    tasks.click(f"Open it for others: {HOURS}")
    tasks.news(f"Open for others: {HOURS}")
    expect(card(tasks, HOURS)).not_to_contain_text("Codex")
    # Undoing can't give the task back to the agent, so it is not offered.
    expect(tasks.page.locator("#news").get_by_role("button", name="Undo")).to_have_count(0)


def test_new_task(tasks):
    tasks.click("New task")
    tasks.has_focus("What should be done?")
    tasks.click("Save")
    tasks.sees("Write a short title.")
    tasks.has_focus("What should be done?")
    tasks.press(*"Buy flour")
    tasks.field("More about it").fill("Two kilos.\nThe strong one.")
    tasks.dialog.get_by_label("Area").select_option(label="Bakery website")
    tasks.click("Save")
    tasks.news("Saved: Buy flour")
    assert tasks.asked("tasks.save") == {"area": "projects/bakery", "title": "Buy flour", "text": "Two kilos.\nThe strong one."}
    expect(lane(tasks, "Open").locator("h3").first).to_have_text("Buy flour")
    tasks.has_focus("New task")


def test_enter_saves(tasks):
    tasks.click("New task")
    tasks.field("What should be done?").fill("Buy butter")
    tasks.press("Enter")
    tasks.news("Saved: Buy butter")
    assert len(tasks.program.called("tasks.save")) == 1


def test_edit(tasks):
    tasks.click(f"Edit: {EMAIL}")
    expect(tasks.field("What should be done?")).to_have_value(EMAIL)
    tasks.field("More about it").fill("Allow a plus sign.")
    tasks.click("Save")
    tasks.news(f"Saved: {EMAIL}")
    assert tasks.asked("tasks.save") == {"id": tasks.item(EMAIL), "area": "projects/bakery", "title": EMAIL, "text": "Allow a plus sign."}
    expect(card(tasks, EMAIL)).to_contain_text("Allow a plus sign.")


def test_closing_the_form(tasks):
    tasks.click("New task")
    tasks.press("Escape")  # nothing is written, so nothing is asked
    expect(tasks.dialog).to_have_count(0)
    tasks.click("New task")
    tasks.field("What should be done?").fill("A long thought")
    tasks.press("Escape")
    tasks.click("Keep writing")
    expect(tasks.field("What should be done?")).to_have_value("A long thought")
    tasks.press("Escape")
    tasks.click("Throw it away")
    expect(tasks.dialog).to_have_count(0)
    assert tasks.program.called("tasks.save") == []


def test_a_password_in_a_task(tasks):
    tasks.expects("tasks.save")
    tasks.click("New task")
    tasks.field("What should be done?").fill("Log in")
    tasks.field("More about it").fill("password: 1234")
    tasks.click("Save")
    tasks.dialog.get_by_text("This text looks like it has a password in it.").wait_for()
    expect(tasks.field("More about it")).to_have_value("password: 1234")


def test_one_area_only(tasks):
    tasks.field("Area").select_option(label="Work")
    expect(tasks.page.locator(".task h3")).to_have_text([MENU])
    expect(lane(tasks, "In progress")).to_contain_text("No agent is working on a task.")
    tasks.click("New task")
    expect(tasks.dialog.get_by_label("Area")).to_have_value("work")


def test_long_text_and_many_tasks(open_app):
    def prepare(app):
        for n in range(45):
            app.program.add("task", "personal", f"Task {n}", "text", person(), app.program.ago(n * 1000), logged=False)
        app.program.add("task", "personal", "Long one", "\n".join(f"Step {n}" for n in range(40)), person(), logged=False)

    app = open_app("empty", "#/tasks", prepare=prepare)
    expect(lane(app, "Open").locator(".task")).to_have_count(20)
    expect(lane(app, "Open").locator("h2")).to_have_text("Open 46")
    card(app, "Long one").locator("summary").click()
    expect(card(app, "Long one").locator(".lines li")).to_have_count(40)
    app.click("Show more (26 left)")
    expect(lane(app, "Open").locator(".task")).to_have_count(46)


def test_two_agents_change_the_same_file(open_app):
    def prepare(app):
        app.program.warnings = ["Codex and Hermes both want to change contact.css."]

    app = open_app(path="#/tasks", prepare=prepare)
    expect(app.page.locator(".note.warn")).to_contain_text("Careful: Codex and Hermes both want to change contact.css.")


def test_no_tasks(open_app):
    app = open_app("empty", "#/tasks")
    app.sees("No tasks yet", "Write down what should be done. Your agents find it when they start.")
    app.click("New task")
    app.field("What should be done?").fill("The first one")
    app.click("Save")
    expect(lane(app, "Open").locator("h3")).to_have_text(["The first one"])


def test_a_change_that_does_not_work(tasks):
    tasks.expects("tasks.set")
    tasks.program.errors["tasks.set"] = [Problem("not_found", "This task doesn't exist any more.")]
    tasks.click(f"Mark as done: {EMAIL}")
    tasks.news("This task doesn't exist any more.")
    expect(tasks.button(f"Mark as done: {EMAIL}")).to_be_enabled()
