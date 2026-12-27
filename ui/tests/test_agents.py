"""Agents: connect with a look at every change, options, disconnect, bring in what they know, other agents, passwords."""

import re

import pytest
from playwright.sync_api import expect

from mock.data import CLOSING, FLIPPED, LONG_WORD, PICTURE, SCRIPT, found, from_everywhere, odd_skill, source
from mock.program import NOTHING, Problem

ALL ={"text": True, "skills": True, "tools": True, "extras": True, "start_note": True, "unasked": True}
# A connection from before the person could allow this.
OLDER = {**ALL, "unasked": False}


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
    expect(plan.nth(1).locator("li.add .line")).to_have_text(['  "theme": "dark",', '  "memory": { "command": "mytopus" }', '  "allow": ["mcp__mytopus__*"]'])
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
    assert agents.asked("agents.connect")["options"] == {**OLDER, "extras": False}


ASKING = "Use Mytopus without asking"


def test_use_mytopus_without_asking(agents):
    """Ticked at first for a new connection, and never for one that is there already."""
    open_agent(agents, "Codex")
    expect(agents.field(ASKING)).not_to_be_checked()
    expect(agents.button("Make these changes")).to_have_count(0)
    agents.sees("This is only about Mytopus")
    expect(agents.main).not_to_contain_text("It also counts for Grok Build, but not for its app.")
    agents.tick(ASKING)
    agents.sees("Lets Codex use Mytopus without asking")
    agents.click("Make these changes")
    agents.news("Saved: Codex")
    assert agents.asked("agents.connect")["options"] == ALL
    expect(agents.field(ASKING)).to_be_checked()
    agents.field(ASKING).uncheck()
    agents.click("Make these changes")
    assert agents.asked("agents.connect", times=2)["options"] == OLDER
    expect(agents.button("Make these changes")).to_have_count(0)

    agents.go("#/agents")
    open_agent(agents, "Claude Code")
    expect(agents.field(ASKING)).not_to_be_checked()
    agents.sees("It also counts for Grok Build, but not for its app.")
    # Hermes does not ask, so there is nothing to choose.
    agents.go("#/agents")
    open_agent(agents, "Hermes")
    expect(agents.field("Your skills")).to_be_visible()
    expect(agents.field(ASKING)).to_have_count(0)
    agents.go("#/agents")
    agents.link("Connect: Antigravity").click()
    expect(agents.field(ASKING)).to_be_checked()


def test_a_permission_without_effect_is_not_sent(agents):
    agents.link("Connect: Other agents").click()
    agents.title("Other agents")
    expect(agents.field(ASKING)).to_have_count(0)
    agents.click("Connect")
    agents.news("Connected: Other agents")
    assert agents.asked("agents.connect")["options"] == OLDER
    expect(agents.button("Make these changes")).to_have_count(0)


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
    expect(app.button(re.compile("Bring in"), exact=False)).to_have_text("Bring in nothing")
    app.click("Tick all")
    app.field("Fact 1").uncheck()
    app.field("Into which area?").select_option(label="Work")
    app.click("Bring in 3 entries")
    app.sees("3 entries were brought in.")
    assert app.asked("agents.bring_in") == {"id": "codex", "area": "work", "keys": ["k0", "k2", "k3"], "left": ["k1"]}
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


def knows(*things, reviewed=False):
    """For `prepare`: what Codex knows, and whether the person has looked at it."""

    def prepare(app):
        next(one for one in app.program.agents if one["id"] == "codex")["reviewed"] = reviewed
        app.program.known["codex"] = list(things)

    return prepare


def test_look_once(open_app):
    """Until then, Mytopus does not keep the agent up to date. The card and the page of the agent say so."""
    app = open_app(path="#/agents", prepare=knows(found("a", "fact", "Lunch", "At noon.", "C:\\lunch.md")))
    expect(card(app, "Codex")).to_contain_text("Look once at what it already knows")
    expect(card(app, "Claude Code")).not_to_contain_text("Look once")
    expect(card(app, "Antigravity")).not_to_contain_text("Look once")  # not connected
    expect(card(app, "Kitchen helper")).not_to_contain_text("Look once")  # Mytopus does not know its files
    open_agent(app, "Codex")
    app.sees("After that, Mytopus can keep this agent up to date.")
    app.click("Look at it")
    app.has_focus("What it already knows")
    expect(app.button("Look at it")).to_have_count(0)
    app.click("Bring in one entry")
    app.sees("One entry was brought in.", "From now on, Mytopus keeps looking for what is new.", "In Settings you choose what comes in by itself.")
    app.misses("Look once at what it already knows")
    assert app.asked("agents.bring_in") == {"id": "codex", "area": "personal", "keys": ["a"], "left": []}
    app.link("Open Settings").click()
    app.title("Settings")
    app.go("#/agents")
    expect(card(app, "Codex")).not_to_contain_text("Look once")


def test_where_it_is_from(open_app):
    """What somebody else made has a group of its own, and no tick at first."""
    app = open_app(path="#/agents/codex", prepare=knows(*from_everywhere("C:\\Users\\sam\\.codex")))
    app.click("Look at it")
    app.sees("From your account and from plugins", "Some of it may be private work or belong to your company.")
    for title, words, is_ticked in [
        ("Tidy up", "A ready-made command, as a skill for your other agents", True),
        ("Prices with two digits", "Only for work in the folder bakery", True),
        ("Travel costs", "From your account", False),
        ("Draw a chart", "From the plugin Charts", False),
    ]:
        expect(app.field(title)).to_have_accessible_description(words)
        expect(app.field(title)).to_be_checked(checked=is_ticked)
    expect(app.field("Holidays in August")).to_have_accessible_description("")
    expect(app.page.locator(".added .tick")).to_have_count(2)
    # Each group has its own button.
    app.click("Take away all ticks")
    expect(app.button("Bring in nothing")).to_be_visible()
    app.click("Tick all: From your account and from plugins")
    app.field("Travel costs").uncheck()
    app.click("Bring in one entry")
    app.sees("One entry was brought in.")
    assert app.asked("agents.bring_in") == {"id": "codex", "area": "personal", "keys": ["plugin"], "left": ["own", "command", "project", "account"]}


def test_a_source_without_a_name(open_app):
    things = [found("a", "skill", "Chart", "Text", "C:\\a", source=source("plugin")), found("b", "skill", "Prices", "Text", "C:\\b", source=source("project"), area="work")]
    app = open_app(path="#/agents/codex", prepare=knows(*things))
    app.click("Look at it")
    expect(app.field("Chart")).to_have_accessible_description("From a plugin")
    expect(app.field("Prices")).to_have_accessible_description("Only for work in one folder")


def test_a_project_has_its_own_area(open_app):
    """The question for the area is only there for what can go anywhere."""
    app = open_app(path="#/agents/codex", prepare=knows(*from_everywhere("C:\\Users\\sam\\.codex")))
    app.click("Look at it")
    expect(app.field("Into which area?")).to_have_accessible_description("What is only for work in one folder goes into the area of that folder.")
    app.field("Into which area?").select_option(label="Work")
    app.click("Bring in 3 entries")
    app.sees("3 entries were brought in.")
    areas = {title: app.program.shown(app.program.items[app.item(title)])["area"] for title in ("Holidays in August", "Prices with two digits")}
    assert areas == {"Holidays in August": "work", "Prices with two digits": "projects/bakery"}


def test_only_something_from_a_project(open_app):
    app = open_app(path="#/agents/codex", prepare=knows(from_everywhere("C:")[2]))
    app.click("Look at it")
    expect(app.button("Bring in one entry")).to_be_visible()
    expect(app.field("Into which area?")).to_have_count(0)


def test_bring_in_nothing(open_app):
    """That is a decision too: what has no tick stays out, and Mytopus begins to look for what is new."""
    things = [
        found("a", "fact", "Lunch", "At noon.", "C:\\lunch.md"),
        odd_skill("b", "C:\\Users\\sam\\.codex"),
        found("c", "skill", "Chart", "Text", "C:\\c", source=source("plugin", "Charts")),
        found("d", "fact", "Tea", "At four.", "C:\\tea.md", known=True),
        found("e", "fact", "Login", "", "C:\\login.md", problem="There is a password in it."),
    ]
    app = open_app(path="#/agents/codex", prepare=knows(*things))
    app.click("Look at it")
    app.field("Lunch").uncheck()
    app.click("Bring in nothing")
    app.sees("Nothing was brought in.", "From now on, Mytopus keeps looking for what is new.")
    assert app.asked("agents.bring_in") == {"id": "codex", "area": "personal", "keys": [], "left": ["a", "b", "c"]}
    app.misses("Look once at what it already knows")
    # It is said. Only another choice makes a new decision.
    expect(app.button("Bring in nothing")).to_have_count(0)
    app.tick("Lunch")
    app.click("Bring in one entry")
    app.sees("One entry was brought in.")


def test_left_out_before(open_app):
    """It has no tick, comes last in its group, and the person can still change their mind."""
    things = [
        found("a", "fact", "Lunch", "At noon.", "C:\\lunch.md", left=True),
        found("b", "fact", "Tea", "At four.", "C:\\tea.md"),
        found("c", "skill", "Chart", "Text", "C:\\c", source=source("plugin", "Charts"), left=True),
        found("d", "skill", "Table", "Text", "C:\\d", source=source("plugin", "Charts")),
    ]
    app = open_app(path="#/agents/codex", prepare=knows(*things, reviewed=True))
    app.click("Look for it")
    expect(app.page.locator(".known .tick-text > label")).to_have_text(["Tea", "Lunch", "Table", "Chart"])
    expect(app.field("Lunch")).not_to_be_checked()
    expect(app.field("Lunch")).to_have_accessible_description("You left this out before.")
    expect(app.field("Chart")).to_have_accessible_description("From the plugin Charts You left this out before.")
    expect(app.field("Tea")).to_be_checked()
    app.click("Bring in one entry")
    app.sees("One entry was brought in.")
    assert app.asked("agents.bring_in") == {"id": "codex", "area": "personal", "keys": ["b"], "left": ["a", "c", "d"]}
    app.tick("Lunch")
    app.click("Bring in one entry")
    assert app.asked("agents.bring_in", times=2) == {"id": "codex", "area": "personal", "keys": ["a"], "left": ["c", "d"]}


def test_only_things_that_were_left_out(open_app):
    """There is nothing to decide again."""
    app = open_app(path="#/agents/codex", prepare=knows(found("a", "fact", "Lunch", "At noon.", "C:\\lunch.md", left=True), reviewed=True))
    app.click("Look for it")
    app.sees("There is nothing new here.", "You left this out before.")
    expect(app.button(re.compile("Bring in"), exact=False)).to_have_count(0)
    app.tick("Lunch")
    expect(app.button("Bring in one entry")).to_be_visible()


def test_it_stays_left_out(open_app):
    """What the person took the tick from has none the next time they look."""
    app = open_app(path="#/agents/codex", prepare=knows(found("a", "fact", "Lunch", "At noon.", "C:\\lunch.md")))
    app.click("Look at it")
    app.field("Lunch").uncheck()
    app.click("Bring in nothing")
    app.sees("Nothing was brought in.", "You left this out before.")
    expect(app.field("Lunch")).not_to_be_checked()
    app.page.reload()
    app.click("Look for it")
    expect(app.field("Lunch")).not_to_be_checked()


def test_nothing_to_bring_in(open_app):
    app = open_app(path="#/agents/codex", prepare=knows())
    app.click("Look at it")
    app.sees("There is nothing new here.")
    app.click("OK, keep looking from now on")
    app.sees("From now on, Mytopus keeps looking for what is new.")
    assert app.asked("agents.bring_in") == {"id": "codex", "area": "personal", "keys": [], "left": []}
    expect(app.button("OK, keep looking from now on")).to_have_count(0)


def test_nothing_new_from_an_agent_that_was_looked_at(open_app):
    app = open_app(path="#/agents/codex", prepare=knows(reviewed=True))
    app.click("Look for it")
    app.sees("There is nothing new here.")
    expect(app.button("OK, keep looking from now on")).to_have_count(0)


def test_only_what_was_on_the_page_is_left_out(open_app):
    """The agent has learned something since then. The person did not see it, so it is not what they left out."""
    app = open_app(path="#/agents/codex", prepare=knows(found("a", "fact", "Lunch", "At noon.", "C:\\lunch.md")))
    app.click("Look at it")
    app.field("Lunch").uncheck()
    app.program.known["codex"].append(found("b", "fact", "Tea", "At four.", "C:\\tea.md"))
    app.click("Bring in nothing")
    assert app.asked("agents.bring_in")["left"] == ["a"]
    app.sees("At four.")
    app.click("Bring in one entry")
    app.sees("One entry was brought in.")
    assert app.asked("agents.bring_in", times=2) == {"id": "codex", "area": "personal", "keys": ["b"], "left": ["a"]}


def test_it_does_not_work_to_bring_in(open_app):
    app = open_app(path="#/agents/codex", prepare=knows(found("a", "fact", "Lunch", "At noon.", "C:\\lunch.md")))
    app.expects("agents.bring_in")
    app.program.errors["agents.bring_in"] = [Problem("agent_file", "A file of Codex can't be read.")]
    app.click("Look at it")
    app.click("Bring in one entry")
    app.news("A file of Codex can't be read.")
    app.sees("Look once at what it already knows")
    app.misses("From now on, Mytopus keeps looking")
    app.click("Bring in one entry")
    app.sees("One entry was brought in.")


@pytest.mark.parametrize("name", [PICTURE, SCRIPT, CLOSING, LONG_WORD, FLIPPED, "مرحبا بالعالم"])
def test_hostile_sources(open_app, name):
    things = [
        found("a", "skill", "One", "Text", "C:\\a", source=source("plugin", name)),
        found("b", "skill", "Two", "Text", "C:\\b", source=source("project", name), area="work"),
        found("c", "skill", "Three", "Text", "C:\\c", source=source("plugin", name), reasons=[name]),
    ]
    app = open_app(path="#/agents/codex", prepare=knows(*things))
    app.click("Look at it")
    app.sees("From the plugin", "Only for work in the folder")
    if name != FLIPPED:  # its hidden characters have a name there
        expect(app.page.locator(".added")).to_contain_text(f"From the plugin {name}")
    for width in (1280, 380):
        app.page.set_viewport_size({"width": width, "height": 800})
        app.is_tidy()
        app.page.evaluate("document.documentElement.dir = 'rtl'")
        app.is_tidy()
        app.page.evaluate("document.documentElement.dir = 'ltr'")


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
    agents.program.do_agents_bring_in = lambda id, area, keys, left: {"saved": 0, "waiting": 0, "skipped": [{"title": "Shop", "why": "There is a password in it."}]}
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
    agents.click("Add this agent")
    agents.sees("This is still empty.")
    agents.has_focus("Name of the agent")
    agents.field("Name of the agent").fill("  Garden helper ")
    agents.press("Enter")
    expect(agents.dialog.get_by_role("heading")).to_have_text("Connect Garden helper")
    expect(agents.dialog).to_contain_text('"command": "mytopus"')
    assert agents.asked("agents.other") == {"name": "Garden helper", "folder": None}
    agents.dialog.get_by_role("button", name="Close").last.click()
    expect(card(agents, "Garden helper")).to_contain_text("Connected by you")
    expect(agents.link("Garden helper")).to_have_count(0)  # it has no page with options


def test_another_agent_that_is_already_there(agents):
    agents.expects("agents.other")
    agents.field("Name of the agent").fill("codex")
    agents.click("Add this agent")
    agents.sees("This agent is already in the list. Look for it above.")
    expect(agents.field("Name of the agent")).to_have_value("codex")


def test_remove_another_agent(agents):
    agents.click("Remove from the list: Kitchen helper")
    expect(agents.dialog).to_contain_text("Also delete the text from the settings of this agent.")
    agents.dialog.get_by_role("button", name="Remove from the list").click()
    agents.news("Kitchen helper is not in the list any more.")
    assert agents.asked("agents.forget") == {"id": "other-1"}
    expect(card(agents, "Kitchen helper")).to_have_count(0)


FOLDER = "Its folder (can stay empty)"


def add_with_folder(app, name="Garden helper", folder="D:\\Garden"):
    app.field("Name of the agent").fill(name)
    app.field(FOLDER).fill(folder)
    app.click("Add this agent")


def test_an_agent_with_its_folder(agents):
    add_with_folder(agents, folder="  D:\\Garden ")
    agents.title("Garden helper")
    agents.has_focus("Garden helper")
    assert agents.asked("agents.other") == {"name": "Garden helper", "folder": "D:\\Garden"}
    agents.sees("D:\\Garden", "Mytopus can’t know whether this agent reads files that others write into its folder.")
    # Only what counts for it, and nothing is chosen.
    ticks = agents.main.get_by_role("checkbox")
    expect(ticks).to_have_count(2)
    for label in ("Your rules and most useful facts", "Your skills"):
        expect(agents.field(label)).not_to_be_checked()
    agents.sees("Nothing changes in its files.")
    agents.tick("Your skills")
    agents.sees("D:\\Garden\\skills\\check-a-page\\SKILL.md")
    agents.click("Connect")
    agents.news("Connected: Garden helper")
    assert agents.asked("agents.connect")["options"] == {**NOTHING, "skills": True}
    expect(agents.field("Your skills")).to_be_checked()
    agents.sees("Look once at what it already knows")
    expect(agents.button("Remove from the list")).to_have_count(0)  # first it has to be disconnected
    agents.go("#/agents")
    expect(card(agents, "Garden helper")).to_contain_text("D:\\Garden")
    expect(agents.link("Garden helper")).to_be_visible()


def test_the_text_for_an_agent_with_a_folder(agents):
    """The program gives it again whenever the person wants it."""
    add_with_folder(agents)
    agents.title("Garden helper")
    agents.page.reload()
    agents.title("Garden helper")
    agents.click("Show the text")
    expect(agents.dialog.get_by_role("heading")).to_have_text("Connect Garden helper")
    expect(agents.dialog).to_contain_text('"command": "mytopus"')
    agents.press("Escape")
    agents.has_focus("Show the text")


def test_the_text_for_an_agent_without_a_folder(agents):
    agents.click("Show the text: Kitchen helper")
    expect(agents.dialog.get_by_role("heading")).to_have_text("Connect Kitchen helper")
    expect(agents.dialog).to_contain_text('"command": "mytopus"')
    agents.press("Escape")
    agents.has_focus("Show the text: Kitchen helper")
    # Another window has removed it.
    kitchen = next(one for one in agents.program.agents if one["name"] == "Kitchen helper")
    agents.program.agents.remove(kitchen)
    agents.expects("agents.text")
    agents.click("Show the text: Kitchen helper")
    agents.news("You did not add this agent.")
    expect(agents.dialog).to_have_count(0)


@pytest.mark.parametrize(
    ("folder", "words"),
    [
        ("Garden", "This is not the full path of a folder."),
        ("D:\\missing", "This folder does not exist."),
        ("D:\\", "This is a whole drive."),
        ("C:\\Users\\sam", "This is your home folder, with everything that you have."),
        ("C:\\Users\\sam\\.codex\\skills", "This folder belongs to Codex, which Mytopus knows already."),
    ],
)
def test_a_folder_that_does_not_fit(agents, folder, words):
    agents.expects("agents.other")
    add_with_folder(agents, folder=folder)
    agents.sees(words)
    agents.has_focus(FOLDER)
    expect(agents.field(FOLDER)).to_have_attribute("aria-invalid", "true")
    expect(agents.field("Name of the agent")).to_have_value("Garden helper")
    agents.field(FOLDER).fill("D:\\Garden")
    agents.press("Enter")
    agents.title("Garden helper")


def test_the_name_is_taken(agents):
    agents.expects("agents.other")
    add_with_folder(agents, name="Kitchen Helper")
    agents.sees("This agent is already in the list.")
    agents.has_focus("Name of the agent")
    expect(agents.field(FOLDER)).to_have_value("D:\\Garden")
    expect(agents.field(FOLDER)).not_to_have_attribute("aria-invalid", "true")


def test_remove_an_agent_with_a_folder(agents):
    add_with_folder(agents)
    agents.title("Garden helper")
    agents.click("Remove from the list")
    expect(agents.dialog).to_contain_text("The folder and your memory stay as they are.")
    agents.dialog.get_by_role("button", name="Cancel").click()
    assert agents.program.called("agents.forget") == []
    agents.go("#/agents")
    agents.click("Remove from the list: Garden helper")
    agents.press("Escape")
    agents.link("Connect: Garden helper").click()
    agents.click("Remove from the list")
    agents.dialog.get_by_role("button", name="Remove from the list").click()
    agents.news("Garden helper is not in the list any more.")
    agents.title("Agents")
    expect(card(agents, "Garden helper")).to_have_count(0)


def test_an_agent_whose_folder_is_gone(open_app):
    """It is still in the list, so that the person can remove it."""

    def prepare(app):
        app.program.agents.append({**app.program.new_custom("custom", "Garden helper", "D:\\Garden"), "installed": False})

    app = open_app(path="#/agents", prepare=prepare)
    expect(app.button("Remove from the list: Garden helper")).to_be_visible()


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
