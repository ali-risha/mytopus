"""How the page reaches the program: with the password in a browser, and through Tauri in the desktop app."""

import functools
import json

from playwright.sync_api import expect

NOT_CONNECTED = "This page is not connected to Mytopus any more."

# Stands for the desktop app. The requests go to the pretend program, everything else is written down.
DESKTOP = """
  window.asked = [];
  const commands = {
    call: async ({ method, params }) => {
      const headers = { 'Content-Type': 'application/json', 'X-Mytopus-Token': '%TOKEN%' };
      const answer = await fetch(`/api/${method}`, { method: 'POST', headers, body: JSON.stringify(params) });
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
    app.page.add_init_script(DESKTOP.replace("%TOKEN%", app.program.token))
    app.page.goto(app.server.origin)
    app.page.locator("h1").first.wait_for()


def test_the_password_is_only_in_the_memory_of_the_page(app):
    token = app.program.token
    assert token not in app.page.url and "token" not in app.page.url
    kept = app.page.evaluate("({ local: { ...localStorage }, session: { ...sessionStorage }, back: history.length })")
    assert kept == {"local": {}, "session": {"mytopus-page": token}, "back": 2}
    assert token not in app.page.content()
    assert app.context.cookies() == []

    # Loading again works, also on another screen.
    app.go("#/tasks")
    app.title("Tasks")
    app.page.reload()
    app.title("Tasks")
    assert app.page.url == f"{app.server.origin}/#/tasks"


def test_a_page_without_password(open_app):
    app = open_app(start=False)
    app.page.goto(app.server.origin)
    app.sees(NOT_CONNECTED, "Close this page and open Mytopus again. Nothing is lost.")
    assert app.program.calls == []


def test_a_wrong_password(open_app):
    app = open_app(start=False)
    app.expects("refused")
    app.page.goto(f"{app.server.origin}/#token=wrong")
    app.sees(NOT_CONNECTED)
    assert app.page.url == f"{app.server.origin}/"
    assert app.program.calls == []
    assert {status for status, _ in app.server.refused} == {401}


def test_a_new_password_for_an_open_page(app):
    """When Mytopus starts again, the browser may show its new address in the page that is still open."""
    app.go("#/tasks")
    app.title("Tasks")
    app.expects("refused")
    app.program.token = "another-password"
    app.look()
    expect(app.page.locator(".banner")).to_contain_text(NOT_CONNECTED)

    app.go("#token=another-password")
    app.title("4 things wait for your OK")
    expect(app.page.locator(".banner")).to_have_count(0)
    assert app.page.url == f"{app.server.origin}/"
    app.page.go_back()
    app.title("Tasks")
    assert "token" not in app.page.url


def test_a_password_that_looks_odd_is_not_taken(app):
    app.go("#token=<img src=x onerror=alert(1)>")
    app.title("4 things wait for your OK")
    assert app.page.evaluate("sessionStorage.getItem('mytopus-page')") == app.program.token


def test_requests_carry_nothing_but_the_password(open_app):
    seen = []

    def prepare(app):
        app.page.on("request", lambda request: seen.append(request))

    app = open_app(prepare=prepare)
    asked = [request for request in seen if "/api/" in request.url]
    assert asked
    for request in asked:
        headers = request.all_headers()
        assert request.method == "POST"
        assert headers["x-mytopus-token"] == app.program.token
        assert headers["content-type"] == "application/json"
        assert "cookie" not in headers and "referer" not in headers
        assert app.program.token not in request.url
        json.loads(request.post_data)


def answer_with(answer, route):
    route.fulfill(**answer)


def test_answers_that_make_no_sense(app):
    """Something else answers, or the program stumbles. The page stays calm, and what it shows stays there."""
    odd = [
        {"status": 500, "content_type": "text/html", "body": "<h1>window.hacked</h1>"},
        {"status": 500, "content_type": "application/json", "body": '{"code": 5, "message": ["x"]}'},
        {"status": 502, "body": ""},
    ]
    app.go("#/tasks")
    for answer in odd:
        app.page.route("**/api/tasks.set", functools.partial(answer_with, answer))
        app.click("Mark as done: Collect ideas for the winter menu")
        app.news("That did not work.")
        app.page.locator("#news").get_by_role("button", name="Close").click()
        app.page.unroute("**/api/tasks.set")
    assert "window.hacked" not in app.page.content()
    assert len(app.console) == 3 and all("the server responded with a status of 50" in line for line in app.console)
    app.console.clear()


# ---- in the desktop app ----


def test_the_desktop_app_needs_no_password(open_app):
    app = open_app(start=False)
    as_desktop(app)
    app.title("4 things wait for your OK")
    assert app.page.evaluate("[sessionStorage.length, localStorage.length]") == [0, 0]
    app.program.errors["tasks.save"] = []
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


def test_the_browser_page_has_no_desktop_things(open_app):
    app = open_app(path="#/settings")
    app.title("Settings")
    expect(app.field("Start Mytopus with the computer")).to_have_count(0)
    app.click("Choose another place")
    app.tick("Another folder")
    expect(app.field("Path of the folder")).to_be_visible()
    expect(app.button("Choose a folder …")).to_have_count(0)
