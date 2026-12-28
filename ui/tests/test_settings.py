"""Settings: where the copy is kept, what comes in from the agents, the look, the language, folders, saving everything as files, and about the app."""

import re

import pytest
from playwright.sync_api import expect

from mock.contract import INCOMING_KINDS
from mock.data import GOOGLE_DRIVE
from mock.program import USUAL_WAYS, Problem, pretend_server_key


@pytest.fixture
def settings(open_app):
    app = open_app(path="#/settings")
    app.title("Settings")
    return app


def choose_place(app):
    app.click("Choose another place")
    app.sees("A new copy is made in the other place. Choose the new place on your other computers too.")


# ---- where the copy is kept ----


def test_copy_now(settings):
    settings.sees("C:\\Users\\sam\\OneDrive\\Mytopus encrypted copy", "Last copied 2 minutes ago")
    settings.click("Copy now")
    settings.sees("Copying …")
    expect(settings.button("Copy now")).to_be_disabled()
    settings.look()
    settings.sees("Last copied just now")
    expect(settings.button("Copy now")).to_be_enabled()


def test_choose_another_place(settings):
    choose_place(settings)
    expect(settings.field("OneDrive")).to_be_checked()
    settings.tick("Google Drive")
    settings.click("Use this place")
    settings.news("The copy is kept there from now on.")
    assert settings.asked("copy.check") == {"place": {"type": "folder", "path": GOOGLE_DRIVE}}
    assert settings.asked("copy.set") == {"place": {"type": "folder", "path": GOOGLE_DRIVE}}
    settings.sees(GOOGLE_DRIVE)
    expect(settings.page.locator(".water")).to_contain_text("In Google Drive")


def test_a_folder_that_does_not_work(settings):
    choose_place(settings)
    settings.tick("Another folder")
    expect(settings.field("Path of the folder")).to_have_value("")
    settings.click("Use this place")
    settings.has_focus("Path of the folder")
    settings.field("Path of the folder").fill("E:\\missing")
    settings.click("Use this place")
    settings.sees("This folder doesn't exist.")
    # Somebody else's brain is not touched.
    settings.field("Path of the folder").fill("H:\\Other")
    settings.click("Use this place")
    settings.sees("There is already a different brain in this place", "Nothing was changed there.")
    assert settings.program.called("copy.set") == []
    settings.click("Cancel")
    settings.sees("OneDrive")


def test_the_password_of_a_web_folder(settings):
    secret = "-".join(["invented", "password"])
    choose_place(settings)
    settings.fold("My own server").click()
    settings.tick("Nextcloud or another web folder")
    settings.field("Address").fill("https://cloud.example/brain")
    settings.field("User name").fill("sam")
    settings.field("Password").fill(secret)
    settings.click("Use this place")
    settings.news("The copy is kept there from now on.")
    assert settings.asked("copy.set")["secret"] == secret
    expect(settings.field("Password")).to_have_count(0)
    settings.is_nowhere(secret)
    # It is not shown when the place is changed again.
    choose_place(settings)
    expect(settings.field("Address")).to_have_value("https://cloud.example/brain")
    expect(settings.field("Password")).to_have_value("")


def ssh_place(app, host="server.example"):
    choose_place(app)
    app.fold("My own server").click()
    app.tick("Server with SSH")
    app.field("Server").fill(host)
    app.field("User name").fill("sam")
    app.field("Folder on the server").fill("brain")
    app.click("Use this place")


def test_a_new_ssh_server(settings):
    ssh_place(settings)
    expect(settings.dialog.get_by_role("heading")).to_have_text("Is this your server?")
    keys = settings.program.servers["server.example"]
    for key in keys:
        settings.sees(key["fingerprint"])
    # The person has to say which one they compared, because only that one is trusted.
    expect(settings.dialog.locator("[type=radio]:checked")).to_have_count(0)
    settings.click("I compared it, it is my server")
    settings.sees("Choose the one that you compared.")
    settings.fold("I set up the server myself").click()
    settings.sees("ssh-keygen -lf /etc/ssh/ssh_host_ed25519_key.pub", "ssh-keygen -lf /etc/ssh/ssh_host_rsa_key.pub")
    settings.dialog.get_by_role("radio").first.check()
    settings.click("I compared it, it is my server")
    settings.news("The copy is kept there from now on.")
    assert settings.program.trusted == {"server.example": keys[0]["fingerprint"]}
    assert "trust" not in settings.asked("copy.set")


def test_a_server_that_is_not_mine(settings):
    ssh_place(settings)
    settings.dialog.get_by_role("button", name="Cancel").click()
    expect(settings.dialog).to_have_count(0)
    assert settings.program.called("copy.set") == []
    assert settings.program.trusted == {}
    expect(settings.field("Server")).to_have_value("server.example")


def test_a_server_with_another_key_than_before(settings):
    """Somebody could pretend to be the server. The safe choice is the one that Enter takes."""
    settings.program.servers["server.example"] = [pretend_server_key("ED25519", "somebody else")]
    settings.program.trusted["server.example"] = "SHA256:the-old-one"
    ssh_place(settings)
    expect(settings.dialog.get_by_role("heading")).to_have_text("Is this still your server?")
    warning = settings.dialog.get_by_role("alert")
    expect(warning).to_contain_text("This server shows another key than before.")
    expect(warning).to_contain_text("somebody could also pretend to be your server")
    settings.has_focus("Cancel")
    settings.press("Enter")
    expect(settings.dialog).to_have_count(0)
    assert settings.program.called("copy.set") == []
    assert settings.program.trusted["server.example"] == "SHA256:the-old-one"

    settings.click("Use this place")
    expect(settings.dialog.locator(".button.danger")).to_have_text("I compared it, it is my server")
    settings.click("I compared it, it is my server")
    settings.news("The copy is kept there from now on.")


def test_the_server_changes_while_the_person_compares(settings):
    """What was confirmed is not what the server shows now, so the person is asked again."""
    ssh_place(settings)
    settings.dialog.get_by_role("radio").first.check()
    settings.program.servers["server.example"] = [pretend_server_key("ED25519", "somebody else")]
    settings.click("I compared it, it is my server")
    settings.sees(settings.program.servers["server.example"][0]["fingerprint"])
    settings.dialog.get_by_role("button", name="Cancel").click()
    assert settings.program.trusted == {}
    assert settings.program.called("copy.set") == []


def test_stop_keeping_a_copy(settings):
    settings.fold("Stop keeping a copy").click()
    settings.click("Stop it")
    expect(settings.dialog).to_contain_text("What is already in that place stays there. It is encrypted.")
    settings.has_focus("Cancel")
    settings.press("Escape")
    assert settings.program.called("copy.set") == []
    choose_place(settings)
    settings.tick("Only on this computer")  # another way to say the same
    settings.click("Use this place")
    settings.dialog.get_by_role("button", name="Stop it").click()
    settings.news("Your brain is now only on this computer.")
    assert settings.asked("copy.set") == {"place": None}
    settings.sees("Your brain is only on this computer.")
    expect(settings.button("Choose a place")).to_be_visible()


def test_a_problem_with_the_copy(open_app):
    def prepare(app):
        app.program.copy_problem = {"code": "refused", "message": "OneDrive did not let us in.", "hint": "Sign in to OneDrive again."}

    app = open_app(path="#/settings", prepare=prepare)
    expect(app.page.locator("main .note.problem")).to_contain_text("OneDrive did not let us in.")
    app.sees("Sign in to OneDrive again.")
    app.click("Copy now")
    expect(app.page.locator("main .note.problem")).to_have_count(0)


# ---- what comes in from the agents ----

SKILLS = "Skills that you or an agent made"
EVERYTHING = dict.fromkeys(INCOMING_KINDS, "auto")


def way(app, kind, label):
    """One of the three choices for one kind of thing."""
    return app.page.get_by_role("group", name=kind, exact=True).get_by_role("radio", name=label, exact=True)


def chosen(app):
    """Which of the three is chosen, from the first kind to the last."""
    return app.page.locator(".incoming [type=radio]").evaluate_all("all => all.map((one, index) => one.checked ? index % 3 : null).filter((one) => one !== null)")


def test_what_comes_in(settings):
    settings.page.get_by_role("heading", name="What comes in from your agents").wait_for()
    groups = settings.page.locator(".incoming fieldset")
    expect(groups).to_have_count(8)
    for group in groups.all():
        expect(group.get_by_role("radio")).to_have_count(3)
        # Somebody who can't see the page hears what it is.
        expect(group).to_have_accessible_description(re.compile(r"^\w.+\.$"))
    assert chosen(settings) == [0, 1, 1, 1, 1, 1, 1, 1]
    settings.sees("A project from somebody else can bring its own rules.", "Things that look odd always wait for your OK. Passwords are never kept.")

    way(settings, SKILLS, "By itself").check()
    assert settings.asked("settings.set") == {"sync": {"skills": "auto"}}
    settings.settle()
    assert settings.program.settings["sync"] == {**USUAL_WAYS, "skills": "auto"}
    assert chosen(settings) == [0, 1, 0, 1, 1, 1, 1, 1]
    way(settings, "What they learned about you", "Leave it alone").check()
    assert settings.asked("settings.set", times=2) == {"sync": {"facts": "off"}}
    settings.page.reload()
    settings.title("Settings")
    expect(way(settings, "What they learned about you", "Leave it alone")).to_be_checked()
    expect(way(settings, SKILLS, "By itself")).to_be_checked()


def test_a_hint_about_programs(settings):
    """It is there as long as it is true, and nobody is asked anything."""
    hint = "Skills can run programs on this computer."
    settings.misses(hint)
    way(settings, SKILLS, "By itself").check()
    group = settings.page.get_by_role("group", name=SKILLS, exact=True)
    expect(group.get_by_role("status")).to_have_text(hint)
    expect(settings.dialog).to_have_count(0)
    way(settings, SKILLS, "After my OK").check()
    settings.misses(hint)
    way(settings, "Connections to tools", "By itself").check()
    settings.sees("Connections to tools can run programs on this computer.")


def test_all_of_them_at_once(settings):
    settings.click("Everything by itself")
    settings.news("Now everything comes in by itself.")
    assert settings.asked("settings.set") == {"sync": EVERYTHING}
    assert chosen(settings) == [0] * 8
    settings.has_focus("Everything by itself")
    settings.click("Back to the usual choice")
    settings.news("Now it is as at the start.")
    assert settings.program.settings["sync"] == USUAL_WAYS
    assert chosen(settings) == [0, 1, 1, 1, 1, 1, 1, 1]


def test_quick_choices_for_several_kinds(settings):
    """None of them takes away another one, on the page and in the program, also when the program is slow."""
    settings.settle()
    changes = settings.hold("settings.set")
    way(settings, SKILLS, "By itself").check()
    way(settings, "Your instructions", "Leave it alone").check()
    settings.tick("Dark")
    way(settings, SKILLS, "Leave it alone").check()
    way(settings, "Connections to tools", "By itself").check()
    wanted = [0, 2, 2, 1, 1, 0, 1, 1]
    assert chosen(settings) == wanted
    changes.wait_for(1)
    changes.let_go()
    settings.asked("settings.set", times=5)
    settings.settle()
    assert settings.program.called("settings.set") == [{"sync": {"skills": "auto"}}, {"sync": {"rules": "off"}}, {"theme": "dark"}, {"sync": {"skills": "off"}}, {"sync": {"tools": "auto"}}]
    assert chosen(settings) == wanted
    assert settings.program.settings["sync"] == {**USUAL_WAYS, "skills": "off", "rules": "off", "tools": "auto"}


def test_a_late_answer_keeps_the_choices_for_other_kinds(settings):
    """The program says how it was after the first one, when the person has already chosen for another kind."""
    settings.settle()
    answers = settings.hold("settings.get")
    way(settings, SKILLS, "By itself").check()
    answers.wait_for(1)
    answers.arrive(0)
    changes = settings.hold("settings.set")
    way(settings, "Your instructions", "Leave it alone").check()
    way(settings, SKILLS, "Leave it alone").check()
    changes.wait_for(1)
    answers.answer(0)
    settings.page.wait_for_timeout(200)
    assert chosen(settings) == [0, 2, 2, 1, 1, 1, 1, 1]
    changes.let_go()
    answers.let_go()
    settings.settle()
    assert chosen(settings) == [0, 2, 2, 1, 1, 1, 1, 1]
    assert settings.program.settings["sync"] == {**USUAL_WAYS, "skills": "off", "rules": "off"}


def test_a_choice_that_is_not_saved(settings):
    settings.expects("settings.set")
    settings.program.errors["settings.set"] = [Problem("full", "The disk is full.")]
    way(settings, SKILLS, "By itself").click()
    settings.news("The disk is full.")
    expect(way(settings, SKILLS, "After my OK")).to_be_checked()  # as the program has it
    settings.program.errors["settings.set"] = [Problem("full", "The disk is full.")]
    settings.click("Everything by itself")
    expect(settings.page.locator("#news li").filter(has_text="Now everything")).to_have_count(0)
    settings.settle()
    assert chosen(settings) == [0, 1, 1, 1, 1, 1, 1, 1]


def test_where_to_undo_and_what_they_get(settings):
    notes = settings.page.locator(".incoming-notes")
    notes.get_by_role("link", name="Agents").click()
    settings.title("Agents")
    settings.go("#/settings")
    notes.get_by_role("link", name="Home").click()
    settings.sees("Saved lately")


# ---- look and language ----


def background(app):
    return app.page.evaluate("getComputedStyle(document.body).backgroundColor")


def test_look(settings):
    light = background(settings)
    settings.tick("Dark")
    settings.until("light => getComputedStyle(document.body).backgroundColor !== light", light)
    dark = background(settings)
    assert settings.asked("settings.set") == {"theme": "dark"}
    settings.page.reload()
    settings.title("Settings")
    # A slow computer can show the title a moment before the look.
    settings.until("dark => getComputedStyle(document.body).backgroundColor === dark", dark)
    # "Like the computer" follows it at once.
    settings.tick("Like the computer")
    settings.until("light => getComputedStyle(document.body).backgroundColor === light", light)
    settings.page.emulate_media(color_scheme="dark")
    settings.until("dark => getComputedStyle(document.body).backgroundColor === dark", dark)
    settings.tick("Light")
    settings.until("light => getComputedStyle(document.body).backgroundColor === light", light)


def test_language(settings):
    expect(settings.field("Language").locator("option")).to_have_text(["English"])
    settings.sees("There is only English so far.")


def test_ask_on_each_computer(settings):
    settings.expects("settings.set")
    box = settings.field("Ask on each computer")
    box.check()
    assert settings.asked("settings.set") == {"approve_on_each_computer": True}
    settings.program.errors["settings.set"] = [Problem("full", "The disk is full.")]
    box.click()
    settings.news("The disk is full.")
    expect(box).to_be_checked()  # as the program has it
    box.click()
    assert settings.asked("settings.set", times=3) == {"approve_on_each_computer": False}
    expect(box).not_to_be_checked()


def test_quick_choices_arrive_in_their_order(settings):
    """The last one is what stays, also when the program is slow. And the page does not show the first one again."""
    settings.settle()
    loaded = len(settings.program.called("settings.get"))
    before = len(settings.program.calls)
    changes = settings.hold("settings.set")
    settings.tick("Dark")
    settings.tick("Light")
    changes.wait_for(1)
    settings.page.wait_for_timeout(200)
    assert len(changes.requests) == 1, "The second one only starts when the first one has arrived."
    changes.let_go()
    settings.asked("settings.set", times=2)
    assert settings.program.called("settings.set") == [{"theme": "dark"}, {"theme": "light"}]
    settings.asked("settings.get", times=loaded + 1)
    settings.settle()
    # Nobody has asked how it is in between.
    methods = [method for method, _ in settings.program.calls[before:] if method.startswith("settings.")]
    assert methods[:3] == ["settings.set", "settings.set", "settings.get"]
    assert settings.program.settings["theme"] == "light"
    expect(settings.field("Light")).to_be_checked()


def test_a_late_answer_does_not_bring_back_the_first_choice(settings):
    """The program says how it was after the first one, when the person has already chosen again."""
    settings.settle()
    answers = settings.hold("settings.get")
    settings.tick("Dark")
    answers.wait_for(1)
    answers.arrive(0)
    changes = settings.hold("settings.set")
    settings.tick("Light")
    changes.wait_for(1)
    answers.answer(0)
    settings.page.wait_for_timeout(200)
    expect(settings.field("Light")).to_be_checked()
    changes.let_go()
    answers.let_go()
    settings.settle()
    expect(settings.field("Light")).to_be_checked()
    assert settings.program.settings["theme"] == "light"


# ---- folders, files, about ----


def test_open_the_folders(settings):
    settings.sees("C:\\Users\\sam\\Mytopus")
    settings.click("Open the folder: Your brain")
    assert settings.asked("open") == {"what": "brain_folder"}
    settings.fold("For experts").click()
    settings.sees("Mytopus needs these files itself. Don’t change anything here.")
    settings.click("Open the folder: Files of the app")
    assert settings.asked("open", times=2) == {"what": "data_folder"}


def test_save_everything_as_files(settings):
    settings.expects("export")
    settings.sees("They are not encrypted.")
    settings.click("Save the files")
    settings.has_focus("Path of a folder")
    settings.field("Path of a folder").fill("E:\\missing")
    settings.click("Save the files")
    settings.sees("This folder does not exist.")
    settings.field("Path of a folder").fill("E:\\Backup")
    settings.press("Enter")
    settings.news(f"{len(settings.program.items)} files are saved in a new folder in E:\\Backup.")
    assert settings.asked("export") == {"path": "E:\\Backup"}


def test_about(settings):
    settings.sees("Version 0.1.0", "It sends no data about you to anyone.")
    expect(settings.page.get_by_text("Start with the computer")).to_have_count(0)  # only the desktop app can do that
