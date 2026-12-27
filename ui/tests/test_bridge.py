"""How the page reaches the program: with proofs in a browser, and through Tauri in the desktop app."""

import functools
import json

import pytest
from playwright.sync_api import expect

from mock.proof import digest, prove
from window import BROWSER, in_the_background

HOME = "4 things wait for your OK"
NOT_CONNECTED = "This page is not connected to Mytopus."
OVER = "Mytopus is not running any more."

# Stands for the desktop app. The requests go to the pretend program, everything else is written down.
DESKTOP = """
  window.asked = [];
  const commands = {
    call: async ({ method, params }) => {
      const answer = await fetch(`/desktop/${method}`, { method: 'POST', body: JSON.stringify(params) });
      const body = await answer.json();
      if (!answer.ok) throw body;
      return body;
    },
    pick_folder: async () => window.folder ?? null,
    save_text: async () => window.isSaved ?? true,
    start_with_computer: async ({ on }) => (window.starts = on ?? window.starts ?? false),
  };
  window.__TAURI__ = {
    core: {
      invoke: (command, more) => {
        if (command !== 'call') window.asked.push([command, more]);
        return commands[command](more);
      },
    },
  };
"""


def as_desktop(app):
    app.server.is_desktop = True
    app.page.add_init_script(DESKTOP)
    app.page.goto(app.server.origin)
    app.page.locator("h1").first.wait_for()


def stored(app):
    return app.page.evaluate("({ local: { ...localStorage }, session: { ...sessionStorage } })")


# ---- the address and its code ----


def test_the_key_is_only_in_the_memory_of_the_page(open_app):
    app = open_app(start=False)
    address = app.server.address
    code = address.split("=")[1]
    app.page.goto(address)
    app.title(HOME)
    [key] = app.server.keys
    assert code != key and app.page.url == f"{app.server.origin}/"
    assert stored(app) == {"local": {}, "session": {"mytopus-page": key}}
    assert app.page.evaluate("history.length") <= 2  # perhaps an empty page, and this one
    assert app.context.cookies() == []
    for secret in (code, key):
        assert secret not in app.page.content()

    # Loading again works, also on another screen.
    app.go("#/tasks")
    app.title("Tasks")
    app.page.reload()
    app.title("Tasks")
    assert app.page.url == f"{app.server.origin}/#/tasks"
    assert app.server.keys == [key]


def test_a_page_without_a_code(open_app):
    app = open_app(start=False)
    app.page.goto(app.server.origin)
    app.title(NOT_CONNECTED)
    app.sees("Press Enter in the window where you started Mytopus, and you get a new one. Nothing is lost.")
    expect(app.page.get_by_role("button")).to_have_count(0)  # to try again would change nothing
    assert app.program.calls == [] and app.server.refused == []


def test_an_address_works_once(open_app):
    """For example from the history of the browser, or when somebody else saw it."""
    app = open_app(start=False)
    app.expects("refused")
    address = app.server.address
    app.page.goto(address)
    app.title(HOME)
    asked = len(app.program.calls)
    second = app.context.new_page()
    second.goto(address)
    expect(second.locator("h1")).to_have_text(NOT_CONNECTED)
    assert second.url == f"{app.server.origin}/"
    assert second.evaluate("sessionStorage.length") == 0
    second.close()
    assert app.server.refused == [(401, "/key")]
    # The first page still works, also if the old address is opened there again.
    app.go(f"#{address.split('#')[1]}")
    app.look()
    app.asked("state", times=2)
    app.go("#/tasks")
    app.title("Tasks")
    assert len(app.program.calls) > asked and len(app.server.keys) == 1


def test_a_new_address_in_an_open_page(open_app):
    app = open_app(start=False)
    app.page.goto(app.server.origin)
    app.title(NOT_CONNECTED)
    app.go(f"#{app.server.address.split('#')[1]}")
    app.title(HOME)
    assert app.page.url == f"{app.server.origin}/"
    app.go("#/tasks")
    app.title("Tasks")
    app.go(f"#{app.server.address.split('#')[1]}")
    app.title(HOME)
    app.settle()
    assert stored(app)["session"] == {"mytopus-page": app.server.keys[1]}


def test_a_code_that_looks_odd_is_not_taken(app):
    app.go("#code=<img src=x onerror=alert(1)>")
    app.title(HOME)
    assert stored(app)["session"] == {"mytopus-page": app.server.keys[0]}


def test_requests_never_carry_a_secret(open_app):
    seen = []

    def prepare(app):
        app.page.on("request", lambda request: seen.append(request))

    app = open_app(start=False, prepare=prepare)
    address = app.server.address
    app.page.goto(address)
    app.title(HOME)
    app.go("#/memory")
    app.sees("20 entries")
    values = set()
    asked = [request for request in seen if request.method == "POST"]
    paths = [request.url.removeprefix(app.server.origin) for request in asked]
    assert paths[0] == "/key" and paths.count("/key") == 1 and "/api/state" in paths
    for request, path in zip(asked, paths, strict=True):
        headers = request.all_headers()
        assert headers["content-type"] == "application/json"
        assert "cookie" not in headers and "referer" not in headers
        values.add(headers["x-mytopus-value"])
        everything = json.dumps([request.url, headers, request.post_data or ""])
        for secret in (address.split("=")[1], *app.server.keys):
            assert secret not in everything
        # What says something only goes to somebody who has just given a proof.
        if path.startswith("/api/") and request.post_data != "{}":
            assert "/hello" in paths[: paths.index(path)]
    assert len(values) == len(asked)


# ---- somebody else answers ----


def answer_with(status, body, route, *, key=None, value=None, kind="application/json", said=None):
    """`key` makes the proof for it. `said` is what the proof is really for."""
    value = value or route.request.headers["x-mytopus-value"]
    headers = {}
    if key:
        headers["X-Mytopus-Proof"] = prove(key, "answer", value, str(status), digest((said or body).encode()))
    route.fulfill(status=status, body=body, content_type=kind, headers=headers)


NEW = json.dumps({"phase": "new", "revision": 1})


@pytest.mark.parametrize("way", ["no proof", "a wrong key", "an old answer", "another text"])
def test_somebody_else_answers(open_app, way):
    """The program has ended, and somebody else who uses this computer listens at its address. They learn nothing, the
    person sees nothing from them, and the page does not ask them again."""
    app = open_app(path="#/areas/work")
    app.fold("Delete this area").click()
    app.click("Delete the area")
    expect(app.dialog).to_have_count(1)
    key = app.server.keys[0]
    more = {
        "no proof": {},
        "a wrong key": {"key": "0" * 64},
        "an old answer": {"key": key, "value": "1"},
        "another text": {"key": key, "said": "{}"},
    }[way]
    got = []

    def answer(route):
        got.append(route.request.url)
        answer_with(200, NEW, route, **more)

    app.page.route("**/api/**", answer)
    app.page.route("**/hello", answer)
    app.look()
    app.title(OVER)
    app.sees("Close this page and open Mytopus again. What you saved is still there.")
    app.has_focus(OVER)  # so a screen reader reads it
    expect(app.dialog).to_have_count(0)
    expect(app.page.locator("nav, button, input, a").filter(visible=True)).to_have_count(0)
    assert stored(app) == {"local": {}, "session": {}}
    assert len(got) == 1

    # Whatever happens now, nothing is sent any more. And after loading again, the page knows nothing.
    app.look()
    app.go("#/memory")
    app.page.wait_for_timeout(300)
    app.title(OVER)
    assert len(got) == 1
    app.page.reload()
    app.title(NOT_CONNECTED)


def test_somebody_else_answers_a_click(open_app):
    """The window says that the program has ended. Nothing else says it too, and nothing from before can be undone there."""
    app = open_app(path="#/tasks", prepare=in_the_background)
    app.click("Mark as done: Check the e-mail address in the order form")
    app.news("Done: Check the e-mail address in the order form")
    app.go("#/computers/test")
    app.field("Recovery key").fill(app.program.key)
    app.settle()
    app.page.route("**/api/**", functools.partial(answer_with, 200, NEW))
    app.click("Test it")
    app.title(OVER)
    app.page.wait_for_timeout(300)
    expect(app.dialog).to_have_count(0)
    expect(app.page.locator("nav, button, input, a").filter(visible=True)).to_have_count(0)


def test_what_the_person_typed_goes_to_nobody_else(open_app):
    """The program ends in the very moment in which the person is ready to send the recovery key."""
    app = open_app("new", prepare=in_the_background)
    app.button("Use my recovery kit", exact=False).click()
    app.click("Next")
    app.click("Next")
    app.field("Recovery key").fill(app.program.key)
    got = []

    def answer(route):
        got.append((route.request.url.removeprefix(app.server.origin), route.request.post_data))
        answer_with(200, "{}", route)

    app.page.route("**/hello", answer)
    app.page.route("**/api/**", answer)
    app.click("Next")
    app.title(OVER)
    assert got == [("/hello", None)]
    app.is_nowhere(app.program.key)


def test_a_page_that_was_ready_does_not_go_to_the_set_up(app):
    """Nobody expects to be asked for the recovery key all of a sudden."""
    app.go("#/tasks")
    app.title("Tasks")
    app.becomes("new")
    app.title("Please open Mytopus again")
    app.sees("Mytopus can’t find your memory on this computer.", "Put the folder back if you can.")
    app.try_again()
    app.title("Please open Mytopus again")
    app.program.phase = "ready"
    app.click("Try again")
    app.title("Tasks")


def test_answers_that_make_no_sense(app):
    """The program stumbles. The page stays calm, and what it shows stays there."""
    odd = [
        (500, "<h1>window.hacked</h1>", "text/html"),
        (500, '{"code": 5, "message": ["x"]}', "application/json"),
        (502, "", "text/plain"),
    ]
    app.go("#/tasks")
    for status, body, kind in odd:
        app.page.route("**/api/tasks.set", functools.partial(answer_with, status, body, key=app.server.keys[0], kind=kind))
        app.click("Mark as done: Collect ideas for the winter menu")
        app.news("That did not work.")
        app.page.locator("#news").get_by_role("button", name="Close").click()
        app.page.unroute("**/api/tasks.set")
    assert "window.hacked" not in app.page.content()
    # Firefox writes no line about such an answer.
    assert len(app.console) == (0 if BROWSER == "firefox" else 3) and all("the server responded with a status of 50" in line for line in app.console)
    app.console.clear()


# ---- in the desktop app ----


def test_the_desktop_app_needs_no_key(open_app):
    app = open_app(start=False)
    as_desktop(app)
    app.title(HOME)
    assert stored(app) == {"local": {}, "session": {}}
    assert app.server.keys == []
    app.go("#/memory/no-such-thing")
    app.expects("items.get")
    app.sees("This doesn't exist any more.", "It may have been erased on another computer.")


def test_choose_a_folder(open_app):
    app = open_app("new", start=False)
    as_desktop(app)
    app.button("Start new", exact=False).click()
    app.click("Next")
    app.tick("Another folder")
    app.click("Choose a folder …")
    expect(app.field("Path of the folder")).to_have_value("")  # nothing was chosen
    app.page.evaluate("window.folder = 'E:\\\\Backup'")
    app.click("Choose a folder …")
    expect(app.field("Path of the folder")).to_have_value("E:\\Backup")
    app.click("Next")
    app.title("Your recovery kit")
    assert app.asked("copy.set") == {"place": {"type": "folder", "path": "E:\\Backup"}}


def test_save_the_kit_with_the_desktop_app(open_app):
    app = open_app("new", start=False)
    as_desktop(app)
    app.button("Start new", exact=False).click()
    app.click("Next")
    app.click("Next")
    app.page.evaluate("window.isSaved = false")
    app.click("Save as a file")
    app.until("window.asked.length === 1")
    app.misses("The kit is saved as a file.")
    app.page.evaluate("window.isSaved = true")
    app.click("Save as a file")
    app.news("The kit is saved as a file.")
    command, more = app.page.evaluate("window.asked.at(-1)")
    assert command == "save_text"
    assert more["name"] == "Mytopus recovery kit.txt"
    assert app.program.next_key in more["text"]


def test_start_with_the_computer(open_app):
    app = open_app(path="#/settings", start=False)
    as_desktop(app)
    app.go("#/settings")
    switch = app.field("Start Mytopus with the computer")
    expect(switch).not_to_be_checked()
    switch.check()
    app.until("window.starts === true")
    app.go("#/")
    app.go("#/settings")
    expect(switch).to_be_checked()
    switch.uncheck()
    app.until("window.starts === false")


@pytest.mark.parametrize("is_desktop", [False, True])
@pytest.mark.parametrize("event", ["beforeunload", "pagehide"])
def test_what_the_program_hears_when_the_window_is_closed(open_app, event, is_desktop):
    """The desktop app sends the first event itself, see desktop/src/closing.rs. Browsers on a phone only have the second."""
    app = open_app(start=False)
    if is_desktop:
        as_desktop(app)
    else:
        app.start()
    app.go("#/computers/add")
    app.click("Show the code")
    app.title("Code for the other computer")
    app.settle()
    close = "name => window.dispatchEvent(new Event(name, { cancelable: true }))"
    assert app.page.evaluate(close, event)  # nothing speaks against closing it
    assert app.asked("computers.add_answer") == {"yes": False}
    # A page that stays all the same hears how it ended. And then nothing more has to be said.
    app.title("Nothing was shared")
    app.page.evaluate(close, event)
    app.settle()
    assert len(app.program.called("computers.add_answer")) == 1


def test_the_browser_page_has_no_desktop_things(open_app):
    app = open_app(path="#/settings")
    app.title("Settings")
    expect(app.field("Start Mytopus with the computer")).to_have_count(0)
    app.click("Choose another place")
    app.tick("Another folder")
    expect(app.field("Path of the folder")).to_be_visible()
    expect(app.button("Choose a folder …")).to_have_count(0)
