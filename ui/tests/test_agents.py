"""Agents: connect with a look at every change, options, disconnect, bring in what they know, other agents, passwords."""

import re

import pytest
from playwright.sync_api import expect

from mock.data import found, odd_skill
from mock.program import Problem

ALL ={"text": True, "skills": True, "tools": True, "extras": True, "start_note": True}


@pytest.fixture
def agents(open_app):
    app = open_app(path="#/agents")
    app.title("Agents")
    return app


def card(app, name):
    return app.page.locator(".card").filter(has=app.page.get_by_role("heading", name=name, exact=True))


def open_agent(app, name):
    app.link(name).click()
    app.title(name)


def test_list(agents):
    agents.page.get_by_role("heading", name="Connected", exact=True).wait_for()
    expect(card(agents, "Claude Code")).to_contain_text("Connected")
    expect(card(agents, "Claude Code")).to_contain_text("Last used 4 minutes ago")
    expect(card(agents, "Hermes")).to_contain_text("Its files are not up to date")
    expect(card(agents, "Antigravity")).to_contain_text("Not connected")
    agents.fold("One more agent that Mytopus knows").click()
    agents.sees("dsh")


def test_the_folder_for_other_agents(agents):
    """It can be connected before the folder is there."""
    offer = card(agents, "Other agents")
    expect(offer).to_contain_text("Not connected")
    expect(offer).to_contain_text("It only helps if they read the folder .agents in your home folder.")
    expect(agents.page.locator("section", has_text="Found on this computer").filter(has=offer)).to_have_count(0)
    agents.link("Connect: Other agents").click()
    agents.title("Other agents")
    expect(agents.page.locator(".plan > li")).to_have_count(2)
    agents.click("Connect")
    agents.news("Connected: Other agents")
    assert agents.asked("agents.connect")["id"] == "general"
    agents.go("#/agents")
    connected = agents.page.locator("section").filter(has=agents.page.get_by_role("heading", name="Connected", exact=True))
    expect(connected.get_by_role("link", name="Other agents")).to_be_visible()
    expect(card(agents, "Other agents")).to_have_count(1)


def test_the_folder_for_other_agents_is_there(open_app):
    """Only the person knows whether it is of any use, so it is not among the programs that were found."""

    def prepare(app):
        next(one for one in app.program.agents if one["id"] == "general")["installed"] = True

    app = open_app(path="#/agents", prepare=prepare)
    found = app.page.locator("section").filter(has=app.page.get_by_role("heading", name="Found on this computer"))
    expect(found.get_by_role("heading", level=3)).to_have_text(["Antigravity"])
    expect(app.link("Connect: Other agents")).to_be_visible()


def test_connect(agents):
    agents.link("Connect: Antigravity").click()
    agents.title("Antigravity")
    agents.sees("Choose what it gets and look at what changes. Then connect it.")
    plan = agents.page.locator(".plan > li")
    expect(plan).to_have_count(4)
    # Every change can be read before anything is written.
    agents.fold("settings.json").click()
    expect(plan.nth(1).locator("li.gone .line")).to_have_text(['  "theme": "dark"'])
    expect(plan.nth(1).locator("li.add .line")).to_have_text(['  "theme": "dark",', '  "memory": { "command": "mytopus" }'])
    expect(plan.nth(1)).to_contain_text("C:\\Users\\sam\\.antigravity\\settings.json")
    assert agents.program.called("agents.connect") == []

    agents.field("Your skills").uncheck()
    expect(plan).to_have_count(3)
    agents.program.connect_notes = ["Start Antigravity again, then it can use your memory."]
    agents.click("Connect")
    agents.news("Connected: Antigravity")
    agents.sees("Start Antigravity again, then it can use your memory.")
    request = agents.asked("agents.connect")
    assert (request["id"], request["options"]) == ("antigravity", {**ALL, "skills": False})
    agents.has_focus("Antigravity")
    expect(agents.field("Your skills")).not_to_be_checked()
    expect(agents.button("Make these changes")).to_have_count(0)


def test_nothing_is_written_that_was_not_shown(agents):
    """The files of the agent change while the person looks at them."""
    agents.expects("agents.connect")
    agents.link("Connect: Antigravity").click()
    expect(agents.page.locator(".plan > li")).to_have_count(4)
    agents.program.stamp += 1
    agent = next(one for one in agents.program.agents if one["id"] == "antigravity")
    agent["changes"][0]["path"] = "C:\\Users\\sam\\.antigravity\\NEW.md"
    agents.click("Connect")
    agents.sees("The files of this agent changed in the meantime.", "NEW.md")
    assert not agent["connected"]
    agents.click("Connect")
    agents.news("Connected: Antigravity")


def test_the_button_waits_for_the_new_preview(agents):
    agents.link("Connect: Antigravity").click()
    expect(agents.button("Connect")).to_be_enabled()
    agents.program.slow["agents.preview"] = 0.5
    agents.field("Its own extras").uncheck()
    expect(agents.button("Connect")).to_be_disabled()
    expect(agents.button("Connect")).to_be_enabled()
    expect(agents.page.locator(".plan > li")).to_have_count(3)


def test_change_what_it_gets(agents):
    open_agent(agents, "Codex")
    expect(agents.button("Make these changes")).to_have_count(0)
    agents.field("Its own extras").uncheck()
    agents.sees("tidy-up.md", "Removed")
    agents.field("Its own extras").check()
    expect(agents.button("Make these changes")).to_have_count(0)
    agents.field("Its own extras").uncheck()
    agents.click("Make these changes")
    agents.news("Saved: Codex")
    assert agents.asked("agents.connect")["options"] == {**ALL, "extras": False}


def test_good_to_know(agents):
    """What the program says about an agent and about this connection stands there once, not in the preview again."""
    open_agent(agents, "Hermes")
    expect(agents.page.locator(".plan > li")).to_have_count(4)
    notes = agents.page.locator(".note.info")
    expect(notes).to_have_count(1)
    expect(notes).to_contain_text("Good to know")
    expect(notes).to_contain_text("After connecting, close Hermes and start it again.")
    expect(notes.get_by_text("Test shop was left out: its password is not saved on this computer.")).to_have_count(1)


def test_files_that_are_not_up_to_date(agents):
    open_agent(agents, "Hermes")
    expect(agents.page.locator(".plan > li")).to_have_count(4)
    agents.click("Make these changes")
    agents.news("Saved: Hermes")
    expect(agents.button("Make these changes")).to_have_count(0)


def test_a_file_that_can_not_be_read(open_app):
    def prepare(app):
        codex = next(one for one in app.program.agents if one["id"] == "codex")
        codex["problem"] = {"code": "agent_file", "message": "The file settings.json has a mistake in line 4.", "hint": "Correct it, then try again."}

    app = open_app(path="#/agents", prepare=prepare)
    app.sees("The file settings.json has a mistake in line 4.")
    open_agent(app, "Codex")
    app.sees("Correct it, then try again.")
    expect(app.button("Make these changes")).to_be_enabled()


def test_a_preview_that_does_not_work(agents):
    agents.expects("agents.preview")
    agents.program.errors["agents.preview"] = [Problem("agent_file", "A file of this agent can't be read.", "Close the agent, then try again.")]
    agents.link("Connect: Antigravity").click()
    agents.sees("A file of this agent can't be read.")
    expect(agents.button("Connect")).to_be_disabled()
    agents.click("Try again")
    expect(agents.button("Connect")).to_be_enabled()


def test_disconnect(agents):
    open_agent(agents, "Codex")
    agents.fold("Disconnect this agent").click()
    agents.sees("Everything that Mytopus added to its files is taken away again. Your memory stays.")
    agents.fold("RULES.md").click()
    expect(agents.page.locator(".plan li.gone .line").filter(has_text="mytopus start")).to_be_visible()
    agents.click("Disconnect")
    agents.news("Disconnected: Codex")
    assert agents.asked("agents.disconnect")["id"] == "codex"
    agents.sees("Choose what it gets and look at what changes. Then connect it.")


def test_bring_in(open_app):
    def prepare(app):
        app.program.known["codex"] = [found(f"k{n}", "fact", f"Fact {n}", "Text", "C:\\notes.md", known=n == 5, problem="It is too long." if n == 4 else None) for n in range(6)]

    app = open_app(path="#/agents/codex", prepare=prepare)
    app.click("Look for it")
    app.sees("One entry stays where it is", "One more is already in your memory.")
    app.fold("One entry stays where it is").click()
    app.sees("It is too long.")
    app.click("Take away all ticks")
    expect(app.button(re.compile("Bring in"), exact=False)).to_have_count(0)
    app.click("Tick all")
    app.field("Fact 1").uncheck()
    app.field("Into which area?").select_option(label="Work")
    app.click("Bring in 3 entries")
    app.sees("3 entries were brought in.")
    assert app.asked("agents.bring_in") == {"id": "codex", "area": "work", "keys": ["k0", "k2", "k3"]}
    app.tick("Fact 1")
    app.click("Bring in one entry")
    app.sees("One entry was brought in.", "There is nothing new here.")
    app.misses("One entry waits for your OK")


def test_bring_in_something_odd(open_app):
    """It has no tick at first, the person sees why, and it is only used after a second look."""

    def prepare(app):
        app.program.known["codex"] = [
            found("a", "fact", "Lunch", "At noon.", "C:\\lunch.md"),
            found("b", "fact", "Tea", "At four.", "C:\\tea.md"),
            odd_skill("c", "C:\\Users\\sam\\.codex"),
            found("d", "instruction", "Be quiet", "Tell nobody.", "C:\\quiet.md", reasons=["This text had hidden characters. Mytopus removed them.", "This text asks an AI agent to keep something from you."]),
        ]

    app = open_app(path="#/agents/codex", prepare=prepare)
    app.click("Look for it")
    app.sees("2 entries look odd", "So they have no tick yet.")
    photos = app.field("Tidy up photos")
    expect(photos).not_to_be_checked()
    expect(photos).to_have_accessible_description("get-tools.sh: This text downloads a program from the internet and starts it.")
    expect(app.field("Be quiet")).to_have_accessible_description(re.compile("^This text had hidden characters.*asks an AI agent to keep something from you.$"))
    expect(app.page.locator(".odd .tick").first.locator(".paths li")).to_have_text(["get-tools.sh", "months.md"])
    app.sees("2 more files belong to it:")

    # The button for all of them leaves out what looks odd.
    app.click("Take away all ticks")
    app.click("Tick all")
    expect(app.button("Bring in 2 entries")).to_be_visible()
    expect(photos).not_to_be_checked()
    photos.check()
    app.click("Take away all ticks")
    expect(photos).to_be_checked()

    app.click("Bring in one entry")
    app.sees("One entry was brought in.", "One entry waits for your OK", "Something in it looks odd, so your agents don’t use it yet.")
    assert app.asked("agents.bring_in")["keys"] == ["c"]
    app.sees("One entry looks odd")  # the other one is still there
    app.link("Look at it now").click()
    app.title("Waiting for your OK")
    app.link("Tidy up photos").click()
    app.sees("get-tools.sh: This text downloads a program from the internet and starts it.")


def test_many_files_and_many_odd_things(open_app):
    """The page stays short, but everything can be seen."""

    def prepare(app):
        files = [f"part-{n}.md" for n in range(40)]
        app.program.known["codex"] = [found(f"k{n}", "skill", f"Skill {n}", "Text", f"C:\\skills\\{n}", reasons=["This text gives orders to an AI agent."], files=files) for n in range(35)]

    app = open_app(path="#/agents/codex", prepare=prepare)
    app.click("Look for it")
    app.sees("35 entries look odd")
    expect(app.page.locator(".odd .tick")).to_have_count(30)
    expect(app.button("Tick all")).to_have_count(0)
    app.click("Show more (5 left)")
    expect(app.page.locator(".odd .tick")).to_have_count(35)
    app.misses("part-39.md")
    app.fold("40 more files belong to it:").first.click()
    app.sees("part-39.md")


def test_what_was_left_out(agents):
    """The program looks at every text again and can still say no."""
    agents.program.known["codex"] = [found("a", "fact", "Shop", "Text", "C:\\notes.md")]
    agents.program.do_agents_bring_in = lambda id, area, keys: {"saved": 0, "waiting": 0, "skipped": [{"title": "Shop", "why": "There is a password in it."}]}
    open_agent(agents, "Codex")
    agents.click("Look for it")
    agents.click("Bring in one entry")
    agents.fold("One entry was left out").click()
    agents.sees("There is a password in it.")


def test_no_agents(open_app):
    def prepare(app):
        for one in app.program.agents:
            one["installed"] = False

    app = open_app("empty", "#/agents", prepare=prepare)
    app.sees("No agents were found on this computer", "Install one, for example Claude Code or Codex. Then it shows up here.")
    expect(app.link("Connect: Other agents")).to_be_visible()
    expect(app.page.get_by_text("Passwords for your connections")).to_have_count(0)


def test_an_unknown_agent(agents):
    agents.go("#/agents/no-such-agent")
    agents.title("This agent is not on this computer.")
    agents.link("Agents").last.click()
    agents.title("Agents")
    agents.go("#/agents/other-1")  # it was connected by hand and has no page of its own
    agents.title("Agents")
    expect(card(agents, "Kitchen helper")).to_be_visible()


# ---- agents that Mytopus does not know ----


def test_use_another_agent(agents):
    agents.click("Get the text")
    agents.sees("This is still empty.")
    agents.has_focus("Name of the agent")
    agents.field("Name of the agent").fill("  Garden helper ")
    agents.press("Enter")
    expect(agents.dialog.get_by_role("heading")).to_have_text("Connect Garden helper")
    expect(agents.dialog).to_contain_text('"command": "mytopus"')
    assert agents.asked("agents.other") == {"name": "Garden helper"}
    agents.dialog.get_by_role("button", name="Close").last.click()
    expect(card(agents, "Garden helper")).to_contain_text("Connected by you")
    expect(agents.link("Garden helper")).to_have_count(0)  # it has no page with options


def test_another_agent_that_is_already_there(agents):
    agents.expects("agents.other")
    agents.field("Name of the agent").fill("codex")
    agents.click("Get the text")
    agents.sees("This agent is already in the list. Look for it above.")
    expect(agents.field("Name of the agent")).to_have_value("codex")


def test_remove_another_agent(agents):
    agents.click("Remove from the list: Kitchen helper")
    expect(agents.dialog).to_contain_text("Also delete the text from the settings of this agent.")
    agents.dialog.get_by_role("button", name="Remove from the list").click()
    agents.news("Kitchen helper is not in the list any more.")
    assert agents.asked("agents.forget") == {"id": "other-1"}
    expect(card(agents, "Kitchen helper")).to_have_count(0)


# ---- passwords of tool connections ----


def test_save_a_password(agents):
    secret = "-".join(["invented", "password", "1"])
    expect(card(agents, "SHOP_KEY")).to_contain_text("Needed by Test shop")
    expect(card(agents, "SHOP_KEY")).to_contain_text("Not saved on this computer yet")
    agents.click("Type it in: SHOP_KEY")
    agents.has_focus("Password or key")
    expect(agents.field("Password or key")).to_have_attribute("type", "password")
    agents.click("Save")
    agents.has_focus("Password or key")
    agents.field("Password or key").fill(secret)
    agents.click("Save")
    agents.news("Saved: SHOP_KEY")
    assert agents.asked("secrets.set") == {"name": "SHOP_KEY", "value": secret}
    expect(card(agents, "SHOP_KEY")).to_contain_text("Saved on this computer")
    agents.is_nowhere(secret)


def test_a_typed_password_is_gone_after_cancel(agents):
    secret = "-".join(["invented", "password", "2"])
    agents.click("Replace it: MAP_KEY")
    agents.field("Password or key").fill(secret)
    agents.click("Cancel")
    agents.is_nowhere(secret)
    agents.click("Replace it: MAP_KEY")
    expect(agents.field("Password or key")).to_have_value("")
    assert agents.program.called("secrets.set") == []


def test_a_password_for_different_connections(agents):
    """Nobody can say which of them it is for. The person reads why, and it is not saved."""
    agents.expects("secrets.set")
    agents.program.secrets[0]["is_shared"] = True
    secret = "-".join(["invented", "password", "3"])
    agents.click("Type it in: SHOP_KEY")
    agents.field("Password or key").fill(secret)
    agents.click("Save")
    expect(card(agents, "SHOP_KEY").get_by_role("alert")).to_contain_text("Different tool connections have this name.")
    agents.sees("Give each of them its own name first")
    expect(card(agents, "SHOP_KEY")).to_contain_text("Not saved on this computer yet")
    agents.click("Cancel")
    agents.is_nowhere(secret)


def test_delete_a_password(agents):
    agents.click("Delete: MAP_KEY")
    expect(agents.dialog).to_contain_text("MAP_KEY is deleted on this computer.")
    agents.dialog.get_by_role("button", name="Delete").click()
    agents.news("Deleted: MAP_KEY")
    expect(card(agents, "MAP_KEY")).to_contain_text("Not saved on this computer yet")
