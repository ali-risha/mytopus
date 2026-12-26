"""Areas: who may see what, whether chats are kept, and folders."""

import pytest
from playwright.sync_api import expect

BAKERY = "C:\\Users\\sam\\code\\bakery"


@pytest.fixture
def areas(open_app):
    app = open_app(path="#/areas")
    app.title("Areas")
    return app


def card(app, name):
    return app.page.locator(".card").filter(has=app.page.get_by_role("heading", name=name, exact=True))


def open_area(app, name):
    app.link(name).click()
    app.title(name)


def test_list(areas):
    expect(areas.page.locator(".card h2")).to_have_text(["Personal", "Work", "Bakery website"])
    expect(card(areas, "Personal")).to_contain_text("All connected agents")
    expect(card(areas, "Personal")).to_contain_text("Don’t keep chats")
    expect(card(areas, "Work")).to_contain_text("Claude Code, Codex")
    expect(card(areas, "Work")).to_contain_text("Keep a summary")
    expect(card(areas, "Bakery website")).to_contain_text(BAKERY)
    expect(card(areas, "Bakery website")).to_contain_text("5 facts")


def test_new_area(areas):
    areas.link("New area").click()
    areas.title("New area")
    # Safe at first: nobody sees it, and no chats are kept.
    expect(areas.field("Only these agents").first).to_be_checked()
    expect(areas.field("Claude Code")).not_to_be_checked()
    expect(areas.field("Don’t keep chats")).to_be_checked()
    areas.click("Save")
    areas.sees("This is still empty.")
    areas.has_focus("Name")
    areas.field("Name").fill(" Garden ")
    areas.tick("Codex")
    areas.tick("Keep a summary")
    areas.field("Path of a folder").fill("C:\\garden")
    areas.press("Enter")  # adds the folder, and does not save yet
    expect(areas.page.locator(".paths li")).to_have_count(1)
    assert areas.program.called("areas.save") == []
    areas.field("Path of a folder").fill("C:\\plants")
    areas.click("Save")
    areas.news("Saved: Garden")
    assert areas.asked("areas.save") == {
        "project": True,
        "title": "Garden",
        "all_agents": False,
        "agents": ["codex"],
        "chats": "summaries",
        "folders": ["C:\\garden", "C:\\plants"],
    }
    areas.title("Areas")
    expect(card(areas, "Garden")).to_contain_text("Codex")


def test_change_who_may_see_it(areas):
    open_area(areas, "Work")
    areas.field("Codex").uncheck()
    areas.click("Save")
    areas.news("Saved: Work")
    assert areas.asked("areas.save") == {"id": "work", "title": "Work", "all_agents": False, "agents": ["claude-code"], "chats": "summaries", "folders": []}
    open_area(areas, "Work")
    areas.tick("All connected agents")
    expect(areas.field("Codex")).to_have_count(0)
    areas.click("Save")
    assert areas.asked("areas.save", times=2)["all_agents"] is True
    expect(card(areas, "Work")).to_contain_text("All connected agents")


def test_folders_that_do_not_work(areas):
    areas.expects("areas.save")
    open_area(areas, "Work")
    areas.field("Path of a folder").fill("code")
    areas.click("Add a folder")
    areas.click("Save")
    areas.sees("“code” is not the full path of a folder.")
    areas.click("Remove: code")
    areas.field("Path of a folder").fill(BAKERY)
    areas.click("Add a folder")
    areas.click("Save")
    areas.sees("already belongs to the area “Bakery website”.", "Remove it there first.")
    areas.title("Work")


def test_a_name_that_is_taken(areas):
    areas.expects("areas.save")
    areas.link("New area").click()
    areas.field("Name").fill("Work")
    areas.field("It is for one project").uncheck()
    areas.click("Save")
    areas.sees("There is already an area with this name.", "Choose another name.")
    expect(areas.field("Name")).to_have_value("Work")


def test_changes_are_not_lost(areas):
    open_area(areas, "Work")
    areas.click("Cancel")
    areas.title("Areas")
    open_area(areas, "Work")
    areas.tick("Keep the whole chat")
    areas.link("Home").click()
    areas.click("Keep writing")
    expect(areas.field("Keep the whole chat")).to_be_checked()
    areas.tick("Keep a summary")  # as it was, so there is nothing to lose
    areas.link("Home").click()
    areas.title("4 things wait for your OK")
    assert areas.program.called("areas.save") == []


def test_new_data_does_not_overwrite_what_was_typed(areas):
    open_area(areas, "Work")
    areas.field("Name").fill("Office")
    areas.program.revision += 1
    areas.look()
    areas.page.wait_for_timeout(300)
    expect(areas.field("Name")).to_have_value("Office")
    areas.has_focus("Name")


def test_delete_and_move_the_entries(areas):
    open_area(areas, "Work")
    areas.fold("Delete this area").click()
    areas.click("Delete the area")
    areas.has_focus("Cancel")
    expect(areas.dialog).to_contain_text("There are 6 entries in Work.")
    areas.dialog.get_by_label("Area", exact=True).select_option(label="Bakery website")
    areas.dialog.get_by_role("button", name="Delete the area").click()
    areas.news("Deleted: Work")
    assert areas.asked("areas.delete") == {"id": "work", "move_to": "projects/bakery"}
    expect(areas.page.locator(".card")).to_have_count(2)


def test_delete_the_entries_too(areas):
    open_area(areas, "Bakery website")
    areas.fold("Delete this area").click()
    areas.click("Delete the area")
    areas.dialog.get_by_label("Delete them too").check()
    areas.sees("You can bring them back later.")
    areas.dialog.get_by_role("button", name="Delete the area").click()
    areas.news("Deleted: Bakery website")
    assert areas.asked("areas.delete") == {"id": "projects/bakery"}


def test_an_empty_area_has_nothing_to_move(open_app):
    def prepare(app):
        app.program.areas.append(app.program.new_area("garden", "Garden"))

    app = open_app(path="#/areas/garden", prepare=prepare)
    app.fold("Delete this area").click()
    app.click("Delete the area")
    expect(app.dialog.get_by_role("radio")).to_have_count(0)
    app.press("Escape")
    app.has_focus("Delete the area")
    app.click("Delete the area")
    app.dialog.get_by_role("button", name="Delete the area").click()
    app.news("Deleted: Garden")
    assert app.asked("areas.delete") == {"id": "garden"}


def test_the_first_area_stays(areas):
    open_area(areas, "Personal")
    expect(areas.fold("Delete this area")).to_have_count(0)


def test_an_area_that_is_gone(areas):
    areas.go("#/areas/no-such-area")
    areas.title("This area is not there any more.")
    areas.page.locator("main").get_by_role("link", name="Areas").click()
    areas.title("Areas")


def test_an_agent_that_is_not_here(open_app):
    """An agent of another computer may see the area. Saving here does not take that away."""

    def prepare(app):
        app.program.areas[1]["agents"].append("far-away-agent")

    app = open_app(path="#/areas/work", prepare=prepare)
    expect(app.field("far-away-agent")).to_be_checked()
    app.field("Name").fill("Office")
    app.click("Save")
    assert app.asked("areas.save")["agents"] == ["claude-code", "codex", "far-away-agent"]


def test_no_agent_is_connected(open_app):
    app = open_app("empty", "#/areas/~new")
    app.sees("No agent is connected yet.")
