"""Every screen and dialog of the app, and how a person gets there. For the tests that look at all of them."""

from dataclasses import dataclass
from typing import Callable

from mock.data import FOREIGN_CHANGES, NEW_COMPUTER, NEW_KIT, from_everywhere, quarrel, source
from mock.program import KEY_START, TOO_LATE, agent, pretend_server_key
from window import App

CODE = "0123456789ABCDEFGHJKMNPQR"


# ---- steps ----


def click(name, exact=True):
    return lambda app: app.click(name, exact)


def link(name):
    return lambda app: app.link(name).first.click()


def fold(name):
    return lambda app: app.fold(name).first.click()


def tick(label):
    return lambda app: app.tick(label)


def fill(label, text):
    return lambda app: app.field(label).fill(text)


def answer(computer, text):
    return lambda app: app.answer(computer, text)


def sees(text):
    return lambda app: app.sees(text)


def title(text):
    return lambda app: app.title(text)


def hold(method):
    """What comes after this waits for the program, and it never answers."""
    return lambda app: app.hold(method)


def type_the_end_of_the_key(app):
    app.field("Type the last 6 letters").fill(app.program.next_key[-6:])


def type_the_key(app):
    app.field("Recovery key").fill(app.program.key)


# ---- changes before the page opens ----


def phase(name):
    def prepare(app):
        app.program.phase = name

    return prepare


def tablet_is_lost(app):
    quarrel(app.program)


def by_a_thief(app):
    app.program.phase = "removed"


def too_late(app):
    app.program.signs = None


def exists_twice(app):
    app.program.again = True
    app.program.notices = [{"id": "twice:Laptop", "level": "warn", "message": "“Laptop” seems to exist twice.", "hint": "Set up one of them again.", "can_close": False}]


def one_was_removed(app):
    laptop, desktop = app.program.old_computers
    laptop.update(removed=True, removed_by={"id": desktop["id"], "name": "Desktop", "at": app.program.now()})
    app.program.old_computers, app.program.old_removed, app.program.loss = [desktop], [laptop], 7


def shut_out_with_a_kit(app):
    app.program.phase = "removed"
    app.program.removed_by = [{"id": "kit-1", "name": None, "at": app.program.now()}]
    app.program.copy_problem = {"code": "offline", "message": "OneDrive is away for a moment.", "hint": "Try again later."}


def trouble(app):
    app.program.kit_saved = False
    app.program.copy_problem = {"code": "refused", "message": "OneDrive did not let us in.", "hint": "Sign in to OneDrive again."}
    app.program.notices = [{"id": "n1", "level": "warn", "message": "A file in the brain folder can't be read: notes.md", "hint": "Open the file and look for the mistake.", "can_close": False}]


def news(app):
    app.program.notices = [NEW_COMPUTER, NEW_KIT, FOREIGN_CHANGES]


def something_deleted(app):
    app.program.do_items_delete([app.item("Short answers"), app.item("My time zone")])


def codex_knows_more(app):
    app.program.known["codex"] = app.program.known["antigravity"]


def folder_is_gone(app):
    app.expects("agents.other")


def codex_is_new(app):
    codex = next(one for one in app.program.agents if one["id"] == "codex")
    codex["reviewed"] = False
    app.program.known["codex"] = from_everywhere("C:\\Users\\sam\\.codex")


def propose_from_a_plugin(app):
    app.program.add("skill", "work", "Draw a chart", "Makes a picture from a table.", agent("codex", "Codex", who="import"), waiting=True, reasons=["You want to see new skills first."], source=source("plugin", "Charts"))


def propose_again(app):
    """An agent changes what it has proposed, while the person has it open."""
    program = app.program
    one = app.item("Say what you tested")
    first = program.items[one]["versions"][-1]
    first["waiting"] = False
    text = f"{first['text']} Say also what you did not test."
    program.put(one, first["by"], text=text, waiting=True, reasons=first["reasons"])
    app.look()


def cannot_be_shown(app):
    files = [{"path": "pages/all-pages.txt", "text": "(512340 bytes, can't be shown)"}]
    reasons = ["This is too long to be shown here: pages/all-pages.txt", "An agent wants to add a skill."]
    app.program.add("skill", "work", "Compare two pages", "# Compare two pages", agent("codex", "Codex"), waiting=True, reasons=reasons, files=files)


def nobody_answers(app):
    app.program.add_answers = [("waiting", None)]
    app.program.join_answers = ["waiting"]


def nobody_agrees(app):
    app.program.join_after_yes = ["waiting"]


def was_let_in_for_a_moment(app):
    app.program.add_answers = [("waiting", None), ("withdrawn", "New laptop")]


def was_let_in_already(app):
    app.expects("setup.join_answer")
    app.program.errors["setup.join_answer"] = [TOO_LATE]


def still_copying(app):
    app.program.missing, app.program.unread = [["Desktop"]], [True]


def files_without_a_name(app):
    app.program.unread = [True]


def started_again(app):
    app.expects("setup.recover")
    app.program.opened = None


def only_here(app):
    app.program.place = None


def too_new(app):
    app.program.kit_problem = {
        "code": "changed",
        "message": "The encrypted copy does not know this recovery kit yet.",
        "hint": "Mytopus is updating the copy now. Test the kit again in a minute.",
    }


def another_key(app):
    app.program.servers["server.example"] = [pretend_server_key("ED25519", "somebody else")]
    app.program.trusted["server.example"] = "SHA256:the-old-one"


def codex_does_not_let_go(app):
    app.program.phase = "removed"
    codex = next(one for one in app.program.agents if one["id"] == "codex")
    codex["problem"] = {"code": "agent_file", "message": "The file settings.json has a mistake in line 4.", "hint": "Correct it, then try again."}


def is_closed(app):
    app.silence()
    app.look()
    app.sees("Mytopus does not answer.")


def is_over(app):
    """The program has ended, and something else answers in its place."""
    app.expects("refused")
    app.server.keys.clear()
    app.look()
    app.title("Mytopus is not running any more.")


def is_not_connected(app):
    app.page.evaluate("sessionStorage.clear()")
    app.page.goto(app.server.origin)
    app.title("This page is not connected to Mytopus.")


def has_lost_its_folder(app):
    app.becomes("new")
    app.title("Please open Mytopus again")


@dataclass(frozen=True)
class Stop:
    name: str
    path: str = ""
    steps: tuple = ()
    scene: str = "friendly"
    prepare: Callable | None = None

    def visit(self, browser, **options):
        """Open the app and go to this place."""
        app = App(browser, self.scene, prepare=self.prepare, **options)
        if self.path:
            app.go(self.path)
        for step in self.steps:
            step(app)
        app.settle()
        return app


START_NEW = (click("Start new", exact=False),)
TO_PLACE = (*START_NEW, click("Next"), title("Where should your copy be?"))
TO_KIT = (*TO_PLACE, click("Next"), title("Your recovery kit"))
TO_PROOF = (*TO_KIT, click("I have saved it"), sees("Is it really saved?"))
TO_AGENTS = (*TO_PROOF, type_the_end_of_the_key, click("Check"), title("Which agents should share the memory?"), sees("See what changes in 4 files"))
TO_KNOWN = (*TO_AGENTS, click("Connect 2 agents"), title("What your agents already know"), sees("Sam bakes on Sundays"))
TO_READY = (*TO_KNOWN, tick("Tidy up photos"), click("Bring in 5 entries"), title("Your shared memory is ready"))
ADD_THIS = (click("Add this computer", exact=False), click("Next"), title("Where is your copy?"), click("Next"), title("Type in the code"))
RECOVER = (click("Use my recovery kit", exact=False), click("Next"), title("Where is your copy?"), click("Next"), title("Type in your recovery key"))
OPEN_COPY = (*RECOVER, type_the_key, click("Next"))
OLD_COMPUTERS = (*OPEN_COPY, title("Which of these computers do you still have?"))
ANSWERED = (*OLD_COMPUTERS, answer("Laptop", "I still have it"), answer("Desktop", "It is gone, or I don’t know it"))
TO_NUMBER = (*ADD_THIS, fill("Code from the other computer", CODE), click("Next"), title("Do both computers show the same number?"))
AGREED = (*TO_NUMBER, click("Yes, the same number"), title("Now say yes on your other computer as well"))
LET_IN = (click("Show the code"), title("Do both computers show the same number?"))
OTHER_PLACE = (click("Choose another place"), fold("My own server"))
SSH = (*OTHER_PLACE, tick("Server with SSH"), fill("Server", "server.example"), fill("User name", "sam"), fill("Folder on the server", "brain"))
LOST, NOBODY_KNOWS = "It was lost or stolen", "I don’t know, or nobody could have used it"
PASSWORD, CHANGED = "First change the password of your storage", "That is done, go on"
IS_LOST = (tick(LOST), click("Next"), click(CHANGED))
NEW_BRAIN = (fold("Somebody else had a computer and my recovery kit"), click("Start a new brain with everything in it"), title("Start a new brain with everything in it"))
ITS_FOLDER = "Its folder (can stay empty)"
ADD_WITH_FOLDER = (fill("Name of the agent", "Garden helper"), fill(ITS_FOLDER, "D:\\Garden"), click("Add this agent"), title("Garden helper"), sees("Nothing changes in its files."))

TOUR = [
    Stop("home"),
    Stop("home, empty", scene="empty"),
    Stop("home, trouble", prepare=trouble),
    Stop("home, news", steps=(title("Please look at these 3 things"),), prepare=news),
    Stop("home, undone", steps=(click("Undo: Short answers"), sees("Undone: Short answers"))),
    Stop("memory", "#/memory", (sees("20 entries"),)),
    Stop("memory, empty", "#/memory", (sees("Your memory is still empty"),), scene="empty"),
    Stop("memory, nothing found", "#/memory", (fill("Search your memory", "no such words"), sees("Nothing found"))),
    Stop("memory, a fact", "#/memory", (link("Release day is Thursday"), fold("What changed"), sees("We publish on Fridays at 10:00."))),
    Stop("memory, a skill", "#/memory", (link("Write release notes"), fold("scripts/collect.py"), fold("logo.png"), fold("More"))),
    Stop("memory, two versions", "#/memory", (link("Opening hours"), sees("There are two different versions of this."))),
    Stop("memory, deleted", "#/memory", (click("Show deleted entries"), link("Short answers"), sees("This entry is deleted.")), prepare=something_deleted),
    Stop("memory, select", "#/memory", (click("Select"), click("Select all"), sees("20 selected"))),
    Stop("memory, new", "#/memory/new", (tick("Skill"), fold("Tags"), click("Save"), sees("Write a short title."))),
    Stop("memory, hidden characters", "#/memory/new", (fill("Text", "pay\u200bpal and \u202e turned"), sees("There are 2 hidden characters in this text."))),
    Stop("memory, edit", "#/memory", (link("Write release notes"), click("Edit"), fold("scripts/collect.py"))),
    Stop("memory, move", "#/memory", (link("Short answers"), fold("More"), click("Move to another area"), sees("The area decides which agents can see it."))),
    Stop("memory, erase", "#/memory", (link("Short answers"), fold("More"), click("Erase for good"), sees("Erase this for good?"))),
    Stop("waiting", "#/waiting", (sees("What is new in this list is not used before you say OK."),)),
    Stop("waiting, empty", "#/waiting", (sees("Nothing waits for your OK"),), scene="empty"),
    Stop("waiting, a change", "#/waiting", (link("Check a page"), sees("OK, use it"))),
    Stop("waiting, from a plugin", "#/waiting", (link("Draw a chart"), sees("From the plugin Charts")), prepare=propose_from_a_plugin),
    Stop("waiting, edit first", "#/waiting", (link("How to update the website"), click("Edit first"), sees("Use my wording"))),
    Stop("waiting, a newer version", "#/waiting", (link("Say what you tested"), sees("OK, use it"), propose_again, sees("There is a newer version of this."))),
    Stop(
        "waiting, my own wording",
        "#/waiting",
        (link("Say what you tested"), click("Edit first"), fill("Text", "Say what you tested, and how."), propose_again, click("Look at the new version"), sees("Your wording")),
    ),
    Stop("waiting, a file nobody can see", "#/waiting", (link("Compare two pages"), sees("This can’t be shown here.")), prepare=cannot_be_shown),
    Stop("waiting, two versions", "#/waiting", (link("Opening hours"), sees("Write my own version"))),
    Stop("waiting, my own version", "#/waiting", (link("Opening hours"), click("Write my own version"), sees("Use my version"))),
    Stop("tasks", "#/tasks", (fold("Details"),)),
    Stop("tasks, empty", "#/tasks", (sees("No tasks yet"),), scene="empty"),
    Stop("tasks, new", "#/tasks", (click("New task"), sees("What should be done?"))),
    Stop("chats", "#/chats", (sees("4 chats"),)),
    Stop("chats, empty", "#/chats", (sees("No chats yet"),), scene="empty"),
    Stop("chats, found", "#/chats", (fill("Search your chats", "memory"), sees("One chat found"))),
    Stop("chats, a chat", "#/chats", (link("Opening hours on the contact page"), fold("Look up memory"))),
    Stop("chats, go on", "#/chats", (link("Opening hours on the contact page"), click("Continue in another agent"), sees("Copy this text and paste it into any agent."))),
    Stop("chats, erase", "#/chats", (link("Texts for the winter menu"), click("Erase"), sees("Erase this chat for good?"))),
    Stop("agents", "#/agents", (fold("One more agent that Mytopus knows"), click("Type it in: SHOP_KEY"))),
    Stop("agents, connect", "#/agents/antigravity", (fold("settings.json"), sees('"theme": "dark"'))),
    Stop("agents, a connected one", "#/agents/codex", (tick("Your skills"), fold("Disconnect this agent"), sees("Everything that Mytopus added to its files is taken away again."))),
    Stop("agents, what it knows", "#/agents/codex", (click("Look for it"), sees("Holidays in August")), prepare=codex_knows_more),
    Stop("agents, another one", "#/agents", (fill("Name of the agent", "Garden helper"), click("Add this agent"), sees("Connect Garden helper"))),
    Stop("agents, a wrong folder", "#/agents", (fill("Name of the agent", "Garden helper"), fill(ITS_FOLDER, "D:\\missing"), click("Add this agent"), sees("This folder does not exist.")), prepare=folder_is_gone),
    Stop("agents, one with a folder", "#/agents", ADD_WITH_FOLDER),
    Stop("agents, one with a folder is connected", "#/agents", (*ADD_WITH_FOLDER, click("Connect"), click("Look at it"), sees("There is nothing new here."))),
    Stop("agents, not looked at yet", "#/agents/codex", (sees("Look once at what it already knows"),), prepare=codex_is_new),
    Stop("agents, from everywhere", "#/agents/codex", (click("Look at it"), sees("From the plugin Charts"), click("Bring in 3 entries"), sees("3 entries were brought in.")), prepare=codex_is_new),
    Stop("areas", "#/areas", (sees("Bakery website"),)),
    Stop("areas, one", "#/areas/projects%2Fbakery", (fold("Delete this area"), sees("Delete the area"))),
    Stop("areas, new", "#/areas/~new", (click("Save"), sees("This is still empty."))),
    Stop("areas, delete", "#/areas/work", (fold("Delete this area"), click("Delete the area"), sees("What should happen to the entries?"))),
    Stop("computers", "#/computers", (fold("One removed computer"), sees("Old laptop"))),
    Stop("computers, what happened", "#/computers/computer-2", (click("Next"), sees("Choose an answer."))),
    Stop("computers, the password", "#/computers/computer-2", (tick(LOST), click("Next"), sees(PASSWORD))),
    Stop("computers, since when", "#/computers/computer-2", (*IS_LOST, tick("I know the day"), click("Next"), sees("Choose a day on which"))),
    Stop("computers, remove", "#/computers/computer-2", (*IS_LOST, tick(NOBODY_KNOWS), click("Next"), sees("Do you have your recovery kit here?"))),
    Stop("computers, what is left", "#/computers/computer-2", (*IS_LOST, tick(NOBODY_KNOWS), click("Next"), type_the_key, click("Remove it"), sees("Your other passwords."))),
    Stop("computers, out already", "#/computers/computer-3", (sees("It is removed already."),)),
    Stop("computers, too late", "#/computers/computer-3", (tick("I don’t know this computer"), click("Next"), click(CHANGED), sees("This can’t be undone any more in this brain.")), prepare=too_late),
    Stop("computers, a new brain", "#/computers", NEW_BRAIN),
    Stop("computers, move to a new brain", "#/computers", (fold("Somebody else had a computer and my recovery kit"), click("Move to the new brain"), title("Move to the new brain"))),
    Stop("computers, a new brain without", "#/computers", (*NEW_BRAIN, click("Next"), tick("Desktop"), tick("I know the day"), sees("First day without it"))),
    Stop("computers, a new brain is ready", "#/computers", (*NEW_BRAIN, click("Next"), click("Start the new brain"), click("I have saved it"), type_the_end_of_the_key, click("Check"), title("Your new brain is ready"))),
    Stop("this computer twice", "#/home", (sees("seems to exist twice"),), prepare=exists_twice),
    Stop("computers, two that are shut out", "#/computers", (sees("Tablet removed it on"),), prepare=tablet_is_lost),
    Stop("computers, decide", "#/computers", (link("Remove: Tablet"), tick("I don’t use it any more"), click("Next"), tick("Desktop"), sees("This computer is then out too:")), prepare=tablet_is_lost),
    Stop("computers, add", "#/computers/add", (sees("Show the code"),)),
    Stop("computers, the code", "#/computers/add", (click("Show the code"), title("Code for the other computer")), prepare=nobody_answers),
    Stop("computers, the number", "#/computers/add", LET_IN),
    Stop("computers, a yes on its way", "#/computers/add", (*LET_IN, hold("computers.add_answer"), click("Yes, let it in"), sees("You can still say no."))),
    Stop("computers, a no on its way", "#/computers/add", (*LET_IN, hold("computers.add_answer"), click("No, stop"), sees("Stopping …"))),
    Stop("computers, not added", "#/computers/add", (*LET_IN, click("No, stop"), title("Nothing was shared"))),
    Stop("computers, shut out again", "#/computers/add", (click("Show the code"), title("The other computer is shut out again")), prepare=was_let_in_for_a_moment),
    Stop("computers, new kit", "#/computers/kit", (click("Show my new kit"), sees("Save as a file"))),
    Stop("computers, is it saved", "#/computers/kit", (click("Show my new kit"), click("I have saved it"), click("Check"), sees("This is still empty."))),
    Stop("computers, test a kit", "#/computers/test", (type_the_key, click("Test it"), sees("This kit works."))),
    Stop("computers, a kit that does not work", "#/computers/test", (fill("Recovery key", KEY_START + "0" * 58), click("Test it"), sees("This kit does not open your brain."))),
    Stop("computers, a kit without a copy", "#/computers/test", (type_the_key, click("Test it"), sees("but there is no copy yet")), prepare=only_here),
    Stop("computers, a kit that is too new", "#/computers/test", (type_the_key, click("Test it"), sees("The encrypted copy does not know this recovery kit yet.")), prepare=too_new),
    Stop("settings", "#/settings", (fold("For experts"), fold("Stop keeping a copy"))),
    Stop("settings, everything by itself", "#/settings", (click("Everything by itself"), sees("Skills can run programs on this computer."))),
    Stop("settings, a web folder", "#/settings", (*OTHER_PLACE, tick("Nextcloud or another web folder"), fill("Address", "http://cloud.example"), click("Use this place"), sees("Tick this box, or use an address that starts with https://."))),
    Stop("settings, storage", "#/settings", (*OTHER_PLACE, tick("Online storage with access keys"), sees("Name of the bucket"))),
    Stop("settings, a server", "#/settings", (*SSH, click("Use this place"), sees("Is this your server?"), fold("I set up the server myself"))),
    Stop("settings, another key", "#/settings", (*SSH, click("Use this place"), sees("Is this still your server?")), prepare=another_key),
    Stop("settings, a different brain", "#/settings", (*OTHER_PLACE, tick("Another folder"), fill("Path of the folder", "H:\\Other"), click("Use this place"), sees("There is already a different brain in this place"))),
    Stop("set-up", steps=(title("Hello, this is Mytopus"),), scene="new"),
    Stop("set-up, the name", steps=(*START_NEW, title("What is this computer called?")), scene="new"),
    Stop("set-up, the place", steps=TO_PLACE, scene="new"),
    Stop("set-up, the kit", steps=TO_KIT, scene="new"),
    Stop("set-up, is it saved", steps=TO_PROOF, scene="new"),
    Stop("set-up, agents", steps=(*TO_AGENTS, fold("See what changes in 4 files")), scene="new"),
    Stop("set-up, what they know", steps=TO_KNOWN, scene="new"),
    Stop("set-up, ready", steps=TO_READY, scene="new"),
    Stop("set-up, the code", steps=ADD_THIS, scene="new"),
    Stop("set-up, waiting", steps=(*ADD_THIS, fill("Code from the other computer", CODE), click("Next"), title("In a moment, both computers show a number")), scene="new", prepare=nobody_answers),
    Stop("set-up, the number", steps=TO_NUMBER, scene="new"),
    Stop("set-up, the other yes", steps=AGREED, scene="new", prepare=nobody_agrees),
    Stop("set-up, stopping", steps=(*AGREED, hold("setup.join_answer"), click("Stop"), sees("Stopping …")), scene="new", prepare=nobody_agrees),
    Stop("set-up, not added", steps=(*TO_NUMBER, click("No, stop"), title("This computer was not added")), scene="new"),
    Stop("set-up, already added", steps=(*TO_NUMBER, was_let_in_already, click("No, stop"), title("This computer was already added")), scene="new"),
    Stop("set-up, the key", steps=RECOVER, scene="new"),
    Stop("set-up, not all here", steps=(*OPEN_COPY, title("Not everything is here yet")), scene="new", prepare=still_copying),
    Stop("set-up, files without a name", steps=(*OPEN_COPY, title("Not everything is here yet")), scene="new", prepare=files_without_a_name),
    Stop("set-up, old computers", steps=(*ANSWERED, sees("Could somebody else have it now?")), scene="new"),
    Stop("set-up, one was removed", steps=(*OPEN_COPY, answer("Desktop", "It is gone, or I don’t know it"), tick("Laptop"), sees("That is 7 changes.")), scene="new", prepare=one_was_removed),
    Stop("set-up, not answered", steps=(*OLD_COMPUTERS, click("Next"), sees("Choose an answer.")), scene="new"),
    Stop("set-up, the key once more", steps=(*ANSWERED, started_again, click("Next"), sees("Your copy has to be opened once more.")), scene="new"),
    Stop("locked", prepare=phase("locked")),
    Stop("locked, set up again", steps=(click("Set up this computer again"), sees("Did you restart the computer already?")), prepare=phase("locked")),
    Stop("damaged", prepare=phase("damaged")),
    Stop("damaged, set up again", steps=(click("Set up this computer again"), sees("The old files stay on this computer")), prepare=phase("damaged")),
    Stop("removed", prepare=phase("removed")),
    Stop("removed with a kit", prepare=shut_out_with_a_kit),
    Stop("contested", prepare=phase("contested")),
    Stop("removed, back in", steps=(click("That was not me"), title("Get this computer back in")), prepare=by_a_thief),
    Stop("removed, by whom", steps=(click("That was not me"), click(CHANGED), title("Who should be out?")), prepare=by_a_thief),
    Stop("removed, by a kit", steps=(click("That was not me"), click(CHANGED), sees("Then somebody else may have your recovery kit.")), prepare=shut_out_with_a_kit),
    Stop("removed, the agents", steps=(click("Take Mytopus out of my agents"), sees("Take Mytopus out of your agents?")), prepare=phase("removed")),
    Stop("removed, an agent that stays", steps=(click("Take Mytopus out of my agents"), click("Take it out"), sees("Codex still has something from Mytopus.")), prepare=codex_does_not_let_go),
    Stop("newer", prepare=phase("newer")),
    Stop("closed", "#/memory", (sees("20 entries"), is_closed)),
    Stop("closed for good", steps=(is_over,)),
    Stop("not connected", steps=(is_not_connected,)),
    Stop("no memory any more", steps=(title("4 things wait for your OK"), has_lost_its_folder)),
]
