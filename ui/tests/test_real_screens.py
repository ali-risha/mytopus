"""The real screens with the real program: what a person does, from the first start to a second and a third computer.

The program is the one of test_real_program.py, and everything happens in temporary folders here, too.
"""

import pytest
from playwright.sync_api import expect

from test_real_program import PROGRAM, Computer
from window import FROM_BROWSER, PLACE_WITHOUT_VALUE, App

pytestmark = pytest.mark.skipif(not PROGRAM.is_file(), reason="The real program is not built.")

SCREENS = ["home", "memory", "waiting", "tasks", "chats", "agents", "areas", "computers", "settings"]
SKILL = "---\nname: tidy\ndescription: Tidies up.\n---\nSort by date.\n"


class Screens(App):
    """A browser window on a real program that has a home of its own. `files` are there before the first start."""

    def __init__(self, browser, folder, files):
        self.computer = self.server = Computer(folder)
        for name, text in files.items():
            self.computer.write(name, text)
        self.console, self.errors, self.outside, self.questions = [], [], [], []
        self.context = browser.new_context(viewport={"width": 1280, "height": 800}, locale="en-GB")
        self.context.set_default_timeout(30_000)
        self.context.on("request", self.on_request)
        self.page = self.context.new_page()
        self.page.on("console", lambda message: self.console.append(message.text))
        self.page.on("pageerror", lambda error: self.errors.append(str(error)))
        self.page.on("dialog", self.on_question)
        self.start()

    def close(self):
        self.context.close()
        self.computer.stop()

    def check(self):
        assert self.errors == []
        assert self.outside == []
        assert [line for line in self.console if not FROM_BROWSER.match(line)] == []

    def user_file(self, name):
        return self.computer.folder / "user" / name

    def reads(self, name, text):
        """The program writes this text into a file, sooner or later."""

        def is_there():
            try:
                return text in self.user_file(name).read_text(encoding="utf-8")
            except OSError:  # Windows says no at the moment in which the file is replaced.
                return False

        self.computer.until(is_there, f"{text} in {name}")


@pytest.fixture
def screens(browser, tmp_path):
    expect.set_options(timeout=30_000)
    opened = []

    def open_one(name, **files):
        opened.append(Screens(browser, tmp_path / name, files))
        return opened[-1]

    yield open_one
    try:
        for app in opened:
            app.check()
    finally:
        for app in opened:
            app.close()
        expect.set_options(timeout=6_000)


def begin(app, way, name, copy):
    app.title("Hello, this is Mytopus")
    app.button(way, exact=False).click()
    app.field("Name of this computer").fill(name)
    app.click("Next")
    app.field("Another folder").check()
    app.field("Path of the folder").fill(str(copy))
    app.click("Next")


def groups(app, name):
    """A key or a code, which is shown in small parts."""
    parts = app.page.get_by_role("list", name=name)
    expect(parts).to_be_visible()
    return parts.get_by_role("listitem").all_inner_texts()


def number(app):
    """The number that has to be the same on both computers."""
    app.title("Do both computers show the same number?")
    return app.page.locator(".same-number > :first-child").inner_text()


def show_code(app, button):
    app.click(button)
    app.title("Code for the other computer")
    return "-".join(groups(app, "Code for the other computer"))


def use_code(app, code):
    app.field("Code from the other computer").fill(code.lower())
    app.click("Next")
    app.title("In a moment, both computers show a number")


def write_entry(app, title, text):
    app.go("#/memory")
    app.link("New entry").click()
    app.field("Title").fill(title)
    app.field("Text").fill(text)
    app.click("Save")
    app.news(f"Saved: {title}")


def look_at_every_screen(app):
    """Every screen shows itself without an error."""
    for screen in SCREENS:
        app.go(f"#/{screen}")
        app.page.locator("h1").filter(visible=True).first.wait_for()
        app.page.wait_for_load_state("networkidle")
        expect(app.page.get_by_role("alert").filter(visible=True)).to_have_count(0)
        assert PLACE_WITHOUT_VALUE.findall(app.page.locator("body").inner_text()) == []


def test_from_the_first_start_to_three_computers(screens, tmp_path):
    copy = tmp_path / "copy"
    copy.mkdir()

    # A new brain on the first computer, with an agent that already knows something.
    files = {".claude/CLAUDE.md": "Always answer in Dutch.\n", ".claude/skills/tidy/SKILL.md": SKILL}
    desk = screens("desk", **files)
    begin(desk, "Start new", "Desk", copy)
    desk.title("Your recovery kit")
    key = "".join(groups(desk, "Recovery key"))
    assert key.startswith("AGE-SECRET-KEY-PQ-1")
    desk.click("I have saved it")
    desk.field("Type the last 6 letters").fill(key[-6:].lower())
    desk.click("Check")
    desk.title("Which agents should share the memory?")
    desk.is_nowhere(key)
    expect(desk.field("Claude Code")).to_be_checked()
    desk.click("Connect one agent")
    desk.title("What your agents already know")
    desk.click("Bring in 2 entries")
    desk.title("Your shared memory is ready")
    desk.sees("2 entries were brought in.")
    desk.click("Open Mytopus")
    desk.title("Everything is fine")

    # What the person writes down arrives in the files of the agent.
    write_entry(desk, "The oven", "It needs 20 minutes to get hot.")
    desk.reads(".claude/CLAUDE.md", "It needs 20 minutes to get hot.")
    assert desk.user_file(".claude/CLAUDE.md").read_text(encoding="utf-8").startswith("Always answer in Dutch.\n")

    # A rule that was changed outside of the app waits for an OK.
    folder = desk.user_file("Mytopus/personal/instructions")
    rule = next(file for file in folder.iterdir() if "Dutch" in file.read_text(encoding="utf-8"))
    rule.write_text(rule.read_text(encoding="utf-8").replace("Dutch", "Frisian"), encoding="utf-8")
    desk.computer.until(lambda: desk.computer.ask("state")["waiting"] == 1, "the change waits")
    desk.go("#/waiting")
    desk.sees("Always answer in Frisian.", "Always answer in Dutch.")
    desk.click("OK, use it")
    desk.news("Now in use")
    desk.computer.until(lambda: desk.computer.ask("state")["waiting"] == 0, "nothing waits any more")

    # A second computer gets in with a code, after a yes on both. At first the person says no.
    laptop = screens("laptop")
    begin(laptop, "Add this computer", "Laptop", copy)
    laptop.title("Type in the code")
    desk.go("#/computers")
    desk.link("Add a computer").click()
    use_code(laptop, show_code(desk, "Show the code"))
    first = number(laptop)
    assert number(desk) == first
    laptop.click("No, stop")
    laptop.title("This computer was not added")
    desk.title("Nothing was shared")
    laptop.click("Type in the new code")
    use_code(laptop, show_code(desk, "Show a new code"))
    second = number(laptop)
    assert number(desk) == second != first
    laptop.click("Yes, the same number")
    laptop.title("Now say yes on your other computer as well")
    desk.sees("Laptop wants to share your brain.")
    desk.click("Yes, let it in")
    desk.news("Laptop is added.")
    laptop.title("Which agents should share the memory?")
    laptop.sees("No agents were found on this computer.")
    laptop.click("Next")
    laptop.click("Open Mytopus")
    laptop.title("Everything is fine")
    laptop.go("#/memory")
    laptop.link("The oven").click()
    laptop.sees("It needs 20 minutes to get hot.")

    # What one computer saves arrives on the other one, and in the files of the agent there.
    write_entry(laptop, "The bread", "Rye, with a hard crust.")
    # By itself, each computer looks for news once a minute.
    desk.computer.until(
        lambda: (desk.computer.ask("copy.now"), desk.computer.ask("items.list", query="bread")["total"] == 1)[1],
        "the bread arrives",
    )
    desk.go("#/memory")
    desk.sees("The bread")
    desk.reads(".claude/CLAUDE.md", "Rye, with a hard crust.")

    # A third computer gets in with nothing but the recovery kit.
    phone = screens("phone")
    begin(phone, "Use my recovery kit", "Phone", copy)
    phone.title("Type in your recovery key")
    phone.field("Recovery key").fill(key)
    phone.click("Next")
    phone.title("Which of these computers do you still have?")
    phone.answer("Desk", "I still have it")
    phone.answer("Laptop", "I still have it")
    phone.click("Next")
    phone.title("Which agents should share the memory?")
    phone.is_nowhere(key)
    phone.click("Next")
    phone.click("Open Mytopus")
    phone.go("#/memory")
    phone.sees("The oven", "The bread")

    for app in (desk, laptop, phone):
        look_at_every_screen(app)

    # The first computer has nothing to do with the third one, so it asks the person about it.
    desk.computer.until(
        lambda: (desk.computer.ask("copy.now"), len(desk.computer.ask("computers.list")["computers"]) == 3)[1],
        "three computers",
    )
    desk.go("#/home")
    desk.title("Please look at this")
    desk.sees("“Phone” was added to your brain")
    desk.click("That was me")
    desk.title("Everything is fine")

    # A removed computer says so, and gets nothing any more.
    desk.go("#/computers")
    desk.click("Remove: Phone")
    desk.click("Remove it")
    desk.news("Phone is removed.")
    phone.computer.ask("copy.now")
    phone.computer.until(lambda: phone.computer.ask("state")["phase"] == "removed", "the phone is out")
    phone.look()
    phone.title("This computer was removed")
    phone.click("Take Mytopus out of my agents")
    phone.click("Take it out")
    phone.sees("Your agents on this computer no longer use Mytopus.")


def test_undo_delete_and_erase(screens):
    desk = screens("desk")
    desk.title("Hello, this is Mytopus")
    desk.button("Start new", exact=False).click()
    desk.field("Name of this computer").fill("Desk")
    desk.click("Next")
    desk.field("Only on this computer").check()
    desk.click("Next")
    key = "".join(groups(desk, "Recovery key"))
    desk.click("I have saved it")
    desk.field("Type the last 6 letters").fill(key[-6:])
    desk.click("Check")
    desk.click("Next")
    desk.click("Open Mytopus")
    desk.title("Everything is fine")

    write_entry(desk, "The oven", "It needs 20 minutes to get hot.")
    desk.click("Edit")
    desk.field("Text").fill("It needs 25 minutes to get hot.")
    desk.click("Save")
    expect(desk.page.locator(".detail .lines").first).to_have_text("It needs 25 minutes to get hot.")
    desk.go("#/home")
    desk.button("Undo: The oven").first.click()
    desk.news("Undone: The oven")
    desk.go("#/memory")
    desk.link("The oven").click()
    desk.sees("It needs 20 minutes to get hot.")

    # A password is refused at first.
    token = "ghp_" + "a1B2c3D4e5F6" * 3
    desk.link("New entry").click()
    desk.field("Title").fill("Token")
    desk.field("Text").fill(f"Use {token} for it.")
    desk.click("Save")
    expect(desk.button("Save it anyway")).to_be_visible()
    assert desk.computer.ask("items.list", query="Token")["total"] == 0
    desk.go("#/home")
    desk.dialog.get_by_role("button", name="Throw it away").click()
    desk.title("Everything is fine")
    look_at_every_screen(desk)
