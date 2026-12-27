"""The main ways through the app without a mouse. That every control can be reached is in test_everywhere.py."""

from playwright.sync_api import expect

HOME = "4 things wait for your OK"


def tab_to(app, name, key="Tab"):
    """Press the key until the thing with this name has the focus. Like a person, only when everything is there."""
    app.settle()
    for _ in range(80):
        app.press(key)
        if app.focused().split("\n")[0] == name:
            return
    raise AssertionError(f"With {key}, nobody comes to “{name}”.")


def use(app, name):
    tab_to(app, name)
    app.press("Enter")


def test_set_up(open_app):
    app = open_app("new")
    use(app, "Start new")
    app.title("What is this computer called?")
    app.page.keyboard.type("Kitchen")
    app.press("Enter")

    app.title("Where should your copy be?")
    tab_to(app, "OneDrive")
    app.press("ArrowDown", "ArrowDown")
    app.has_focus("Only on this computer")
    app.press("Enter")

    app.title("Your recovery kit")
    use(app, "I have saved it")
    app.has_focus("Type the last 6 letters")
    app.page.keyboard.type(app.program.next_key[-6:])
    app.press("Enter")

    app.title("Which agents should share the memory?")
    app.sees("See what changes in 4 files")
    tab_to(app, "Codex")
    app.press("Space")
    use(app, "Connect one agent")
    app.title("What your agents already know")
    use(app, "Bring in 3 entries")
    app.title("Your shared memory is ready")
    use(app, "Open Mytopus")
    app.title("Everything is fine")
    app.has_focus("Everything is fine")
    assert app.program.computer["name"] == "Kitchen"
    assert app.program.place is None


def test_recover(open_app):
    app = open_app("new")
    use(app, "Use my recovery kit")
    app.title("What is this computer called?")
    app.press("Enter")
    app.title("Where is your copy?")
    use(app, "Next")
    app.title("Type in your recovery key")
    app.page.keyboard.type(app.program.key)
    app.press("Enter")
    app.title("Which of these computers do you still have?")
    app.has_focus("Which of these computers do you still have?")
    # Nothing is chosen, so the first stop in each group is its first answer.
    app.press("Tab", "Space", "Tab")
    app.has_focus("I still have it")
    app.press("ArrowDown")
    app.has_focus("It is gone, or I don’t know it")
    use(app, "Next")
    app.title("Which agents should share the memory?")
    assert app.asked("setup.recover")["remove"] == ["old-2"]


def test_skip_the_list_of_screens(app):
    app.settle()
    app.press("Tab")
    app.has_focus("Skip to the content")
    app.press("Enter")
    app.has_focus(HOME)
    app.press("Tab")
    app.has_focus("Opening hours")


def test_decide(app):
    use(app, "Look at all 4")
    app.title("Waiting for your OK")
    use(app, "Say what you tested")
    app.has_focus("Say what you tested")
    use(app, "OK, use it")
    app.news("Now in use: Say what you tested")
    app.has_focus("How to update the website")
    use(app, "No, don’t use it")
    app.news("Not used: How to update the website")
    assert len(app.program.called("waiting.approve")) == len(app.program.called("waiting.reject")) == 1


def test_nobody_walks_past_a_button_that_is_not_ready_yet(app):
    app.hold_the_clock()
    app.go(f"#/waiting/{app.item('Say what you tested')}")
    app.has_focus("Say what you tested")
    yes = app.button("OK, use it")
    for name in ("OK, use it", "Edit first", "No, don’t use it"):
        app.press("Tab")
        assert app.focused() == name
    app.press("Shift+Tab", "Shift+Tab")
    app.page.keyboard.press("Enter")
    app.settle()
    assert app.focused() == "OK, use it"
    expect(yes).to_have_attribute("aria-disabled", "true")
    assert app.program.called("waiting.approve") == []
    app.page.clock.run_for(1000)
    expect(yes).not_to_have_attribute("aria-disabled", "true")
    assert app.focused() == "OK, use it"
    app.press("Enter")
    app.asked("waiting.approve")


def test_find_and_change(app):
    use(app, "Memory")
    app.title("Memory")
    app.has_focus("Memory")
    tab_to(app, "Search your memory")
    app.page.keyboard.type("payments")
    app.sees("One entry found")
    use(app, "Test shop for payments")
    app.has_focus("Test shop for payments")
    use(app, "Edit")
    app.has_focus("Edit")
    tab_to(app, "Text")
    app.press("Control+End")
    app.page.keyboard.type(" Always.")
    use(app, "Save")
    app.news("Saved: Test shop for payments")
    app.has_focus("Test shop for payments")
    app.sees("It never charges anyone. Always.")
    use(app, "Edit")
    use(app, "Cancel")
    app.has_focus("Test shop for payments")
    use(app, "Delete")
    app.news("Deleted: Test shop for payments")
    app.press("Control+z")
    app.news("Undone")
    app.sees("One entry found")


def test_a_dialog_keeps_the_focus(app):
    app.go(f"#/memory/{app.item('Short answers')}")
    app.sees("I like short answers with the result first.")
    use(app, "More")
    use(app, "Erase for good")
    app.has_focus("Cancel")
    names = set()
    for _ in range(8):
        app.press("Tab")
        names.add(app.focused())
        # Between the last control and the first one, the browser has its own. In Firefox, the dialog itself is a stop too.
        assert app.page.evaluate("document.activeElement === document.body || document.activeElement.closest('dialog') !== null"), "The focus left the dialog."
    assert {"Close", "Erase for good", "Cancel"} <= names
    app.press("Escape")
    expect(app.dialog).to_have_count(0)
    app.has_focus("Erase for good")


def test_the_menu_of_a_narrow_window(open_app):
    app = open_app(width=380)
    app.title(HOME)
    menu = app.page.locator(".menu-button")
    expect(menu).to_have_attribute("aria-expanded", "false")
    use(app, "Menu")
    expect(menu).to_have_attribute("aria-expanded", "true")
    app.press("Tab")
    app.has_focus("Home")
    app.press("Escape")
    expect(menu).to_have_attribute("aria-expanded", "false")
    expect(menu).to_be_focused()
    app.press("Enter")
    use(app, "Tasks")
    app.title("Tasks")
    app.has_focus("Tasks")
    expect(menu).to_have_attribute("aria-expanded", "false")


def test_choose_the_look(app):
    app.go("#/settings")
    app.title("Settings")
    tab_to(app, "Like the computer")
    app.press("ArrowDown")
    app.has_focus("Light")
    app.press("ArrowDown")
    app.has_focus("Dark")
    assert app.asked("settings.set", times=2) == {"theme": "dark"}


def test_choose_what_comes_in(app):
    """Tab goes from one kind to the next, the arrow keys to the choices of one kind."""
    app.go("#/settings")
    app.title("Settings")
    tab_to(app, "Back to the usual choice")
    app.press("Tab")
    app.has_focus("By itself")  # what they learned
    app.press("Tab")
    app.has_focus("After my OK")  # rules
    app.press("ArrowDown")
    app.has_focus("Leave it alone")
    assert app.asked("settings.set") == {"sync": {"rules": "off"}}
    app.press("Tab")
    app.has_focus("After my OK")  # skills
    app.press("ArrowUp")
    app.has_focus("By itself")
    assert app.asked("settings.set", times=2) == {"sync": {"skills": "auto"}}
    app.settle()
    app.has_focus("By itself")


def test_add_an_agent_with_its_folder(app):
    app.go("#/agents")
    app.title("Agents")
    tab_to(app, "Name of the agent")
    app.page.keyboard.type("Garden helper")
    app.press("Tab")
    app.has_focus("Its folder (can stay empty)")
    app.page.keyboard.type("D:\\Garden")
    app.press("Enter")
    app.title("Garden helper")
    app.has_focus("Garden helper")
    tab_to(app, "Your skills")
    app.press("Space")
    expect(app.button("Connect")).to_be_enabled()
    use(app, "Connect")
    app.news("Connected: Garden helper")
    app.has_focus("Garden helper")
    use(app, "Look at it")
    app.has_focus("What it already knows")
    use(app, "OK, keep looking from now on")
    app.sees("From now on, Mytopus keeps looking for what is new.")


def test_new_task(app):
    app.go("#/tasks")
    use(app, "New task")
    app.has_focus("What should be done?")
    app.page.keyboard.type("Buy flour")
    app.press("Enter")
    app.news("Saved: Buy flour")
    expect(app.page.get_by_role("heading", name="Buy flour")).to_be_visible()
