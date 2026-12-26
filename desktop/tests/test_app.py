"""The whole app, through its real window."""

import json
import winreg

import pytest

import native

TOLD = "You may see the message about the icon once."
YES, NO = 1000, 1001


def notes(home):
    return json.loads((home.own / "desktop.json").read_text(encoding="utf-8"))


def names_that_start_with_windows():
    with winreg.OpenKey(winreg.HKEY_CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\Run") as key:
        return [winreg.EnumValue(key, number)[0] for number in range(winreg.QueryInfoKey(key)[1])]


# ---- what the screens can ask for ----


def test_a_new_person_can_begin(start, look_into, home):
    app = start()
    with look_into(app) as page:
        assert page.run("location.href").startswith("http://tauri.localhost/")
        assert page.call("state")["phase"] == "new"
        assert page.call("items.list")["error"]["code"] == "not_ready"
        page.set_up()
        assert page.call("state")["phase"] == "ready"
        saved = page.call("items.save", kind="fact", area="personal", title="Tür", text="Sie ist grün. 🟢", tags=[])
        assert page.call("items.get", id=saved["id"])["text"] == "Sie ist grün. 🟢"
        # The program that agents start lies next to the app.
        program = page.call("agents.list")
        assert "error" not in program
    assert (home.user / "Mytopus").is_dir()
    assert list(home.elsewhere.iterdir()) == [], "Something was written outside of the home."


def test_strange_requests_get_a_plain_answer(start, look_into):
    with look_into(start()) as page:
        for request in (
            {},
            {"method": None},
            {"method": 5},
            {"method": ["state"]},
            {"method": "nothing.like.this", "params": {}},
            {"method": "", "params": {}},
            {"method": "state", "params": "x"},
            {"method": "items.list", "params": {"unknown": 1}},
            {"method": "state\u0000", "params": {}},
        ):
            problem = page.ask("call", **request)["error"]
            assert set(problem) == {"code", "message", "hint"}, request
            assert problem["code"] in ("invalid", "not_ready", "not_found"), request
            assert problem["message"], request
        assert page.call("state")["phase"] == "new"


def test_nothing_else_can_be_asked_for(start, look_into):
    with look_into(start()) as page:
        for command, args in {
            "saved_text": {},
            "plugin:app|version": {},
            "plugin:event|listen": {"event": "x", "target": {"kind": "Any"}, "handler": 1},
            "plugin:event|emit": {"event": "x", "payload": 1},
            "plugin:path|resolve_directory": {"directory": 1},
            "plugin:webview|create_webview_window": {"options": {"label": "x", "url": "https://example.com"}},
            "plugin:webview|print": {},
            "plugin:webview|set_webview_zoom": {"value": 2},
            "plugin:window|close": {"label": "main"},
            "plugin:window|create": {"options": {"label": "x"}},
            "plugin:window|set_title": {"label": "main", "value": "x"},
            "plugin:resources|close": {"rid": 1},
            "plugin:menu|new": {"kind": "Menu", "handler": 1},
            "plugin:tray|new": {"options": {}, "handler": 1},
            "plugin:image|from_path": {"path": "C:/Windows/win.ini"},
            "plugin:shell|open": {"path": "https://example.com"},
            "plugin:single-instance|x": {},
        }.items():
            error = page.ask(command, **args).get("error")
            assert isinstance(error, str), f"{command} answered {error}"
            assert "not allowed" in error or "not found" in error, error


# ---- the page stays where it is ----


def test_nothing_from_outside_comes_in(start, look_into):
    with look_into(start()) as page:
        refused = page.run(
            """async () => {
              const outside = 'https://example.com/';
              const refused = [];
              addEventListener('securitypolicyviolation', (event) => refused.push(event.effectiveDirective));
              await fetch(outside).then(() => refused.push('FETCHED'), () => {});
              await fetch('http://127.0.0.1:9/').then(() => refused.push('FETCHED'), () => {});
              const add = (name, values) => document.body.append(Object.assign(document.createElement(name), values));
              add('img', { src: outside + 'a.png' });
              add('script', { src: outside + 'a.js' });
              add('script', { textContent: 'window.wasRun = true' });
              add('link', { rel: 'stylesheet', href: outside + 'a.css' });
              add('style', { textContent: 'body { display: none }' });
              add('iframe', { src: outside });
              add('object', { data: outside });
              add('video', { src: outside + 'a.mp4' });
              try { eval('window.wasRun = true'); } catch { refused.push('eval') }
              try { new WebSocket('wss://example.com/'); } catch { }
              try { new Worker('data:text/javascript,1'); } catch { }
              await new Promise((done) => setTimeout(done, 1000));
              return [refused, window.wasRun === true, getComputedStyle(document.body).display];
            }"""
        )
        kinds, was_run, display = refused
        assert not was_run and display != "none" and "FETCHED" not in kinds
        for kind in ("connect-src", "img-src", "script-src-elem", "style-src-elem", "frame-src", "object-src", "media-src", "eval"):
            assert kind in kinds, f"{kind} was not refused, only {kinds}"
        outside = [url for url in page.requests if "example.com" in url and not url.startswith("blob:")]
        assert page.run("performance.getEntriesByType('resource').filter((e) => e.name.includes('example.com') && e.transferSize).length") == 0
        assert len(outside) <= 8, outside


def test_nobody_leaves_the_page(start, look_into):
    app = start()
    with look_into(app) as page:
        page.run("window.isSame = true")
        for source in (
            "location.href = 'https://example.com/'",
            "location.assign('http://127.0.0.1:9/')",
            "location.href = 'file:///C:/Windows/win.ini'",
            "location.href = 'data:text/html,hello'",
            "window.open('https://example.com/')",
            "window.open('index.html')",
            "document.body.append(Object.assign(document.createElement('a'), { href: 'https://example.com/', target: '_blank', id: 'out' })); document.getElementById('out').click()",
            "document.body.append(Object.assign(document.createElement('a'), { href: 'data:text/plain,x', download: 'x.txt', id: 'down' })); document.getElementById('down').click()",
            "document.body.append(Object.assign(document.createElement('form'), { action: 'https://example.com/', id: 'form' })); document.getElementById('form').submit()",
        ):
            page.run(f"() => {{ {source} }}")
            page.page.wait_for_timeout(400)
            assert page.run("window.isSame === true && location.origin") == "http://tauri.localhost", source
        assert len(page.page.context.pages) == 1
        assert page.call("state")["phase"] == "new"
    assert [w for w in native.windows_of(app.process.pid) if native.is_visible(w)] == [app.window]
    assert list(app.home.elsewhere.iterdir()) == []


def test_the_engine_keeps_nothing(start, look_into, home):
    app = start()
    secret = "Purple elephants " + "like tea"
    with look_into(app) as page:
        page.set_up()
        page.call("items.save", kind="fact", area="personal", title=secret, text=secret, tags=[])
        page.run("location.hash = '#/memory'")
        page.page.get_by_text(secret).first.wait_for()
    app.close_window()
    assert app.ends() == 0
    for file in (home.own / "webview").rglob("*"):
        if file.is_file():
            data = native.wait_until(lambda: readable(file), f"{file} can be read", 10)
            assert secret.encode() not in data and secret.encode("utf-16-le") not in data, file


def readable(file):
    try:
        return file.read_bytes() or b"empty"
    except PermissionError:
        return None
    except FileNotFoundError:
        return b"gone"


# ---- dialogs ----


def test_pick_a_folder(start, look_into, home):
    app = start()
    folder = home.user / "Мои проекты & más"
    folder.mkdir()
    with look_into(app) as page:
        page.run("window.answer = window.__TAURI__.core.invoke('pick_folder'); 0")
        native.choose_path(native.dialog_of(app.process.pid), folder)
        assert page.run("window.answer") == str(folder)
        page.run("window.answer = window.__TAURI__.core.invoke('pick_folder'); 0")
        native.cancel(native.dialog_of(app.process.pid))
        assert page.run("window.answer") is None
        # The rest of the app worked meanwhile.
        assert page.call("state")["phase"] == "new"


def test_save_a_text(start, look_into, home):
    app = start()

    def save(page, name, text):
        page.run(
            """([name, text]) => {
              window.answer = window.__TAURI__.core.invoke('save_text', { name, text }).catch((error) => ({ error }));
              return 0;
            }""",
            [name, text],
        )
        return native.dialog_of(app.process.pid)

    text = "Zeile eins\nسطر ٢\n第三行 🐙\n"
    with look_into(app) as page:
        dialog = save(page, "Mytopus recovery kit.txt", text)
        assert native.name_in(dialog).removesuffix(".txt") == "Mytopus recovery kit"
        file = home.user / "Mein Notfall-Zettel.txt"
        native.choose_path(dialog, file)
        assert page.run("window.answer") is True
        assert file.read_bytes() == text.encode()

        native.cancel(save(page, "kit.txt", text))
        assert page.run("window.answer") is False

        dialog = save(page, "../../..\\evil\u202etxt.exe", text)
        assert native.name_in(dialog).removesuffix(".exe") == "eviltxt"
        native.cancel(dialog)
        assert page.run("window.answer") is False

        for wrong in ({}, {"name": "a"}, {"text": "a"}, {"name": 1, "text": "a"}, {"name": "a", "text": {"b": 1}}):
            assert page.ask("save_text", **wrong)["error"]["code"] == "invalid"
        long = page.run(
            """() => window.__TAURI__.core.invoke('save_text', { name: 'a.txt', text: 'a'.repeat(17 << 20) })
              .catch((error) => error.code)"""
        )
        assert long == "too_large"


# ---- starting, closing, coming back ----


def test_there_is_only_one_app(start, look_into):
    first = start()
    window = first.shows_window()
    native.minimize(window)
    native.wait_until(lambda: native.is_minimized(window), "it is minimized")
    second = start()
    assert second.ends() == 0
    native.wait_until(lambda: not native.is_minimized(window), "it comes back")
    assert first.is_running() and first.window == window


def test_closing_ends_the_app(start, home):
    app = start()
    app.close_window()
    assert app.ends() == 0
    assert app.icon is None
    assert not notes(home)["told_that_it_stays"]


def test_it_stays_if_it_starts_with_the_computer(start, look_into, home):
    before = names_that_start_with_windows()
    app = start()
    with look_into(app) as page:
        assert page.ask("start_with_computer", on=None) is False
        assert page.ask("start_with_computer") is False
        assert app.icon is None
        assert page.ask("start_with_computer", on=True) is True
        assert page.ask("start_with_computer", on=None) is True
        assert app.icon
        for wrong in ("yes", 1, []):
            assert page.ask("start_with_computer", on=wrong)["error"]["code"] == "invalid"
    entry = (home.own / "starts-with-the-computer").read_text(encoding="utf-8")
    assert entry.endswith("mytopus-desktop.exe --background")

    app.close_window()
    message = native.dialog_of(app.process.pid)
    assert native.text_of(message) == "Mytopus keeps working", TOLD
    native.press(message, YES)
    native.wait_until(lambda: app.window is None, "the window goes away")
    assert app.is_running() and app.icon

    # A click on the icon brings the window back. The second time, nothing has to be explained.
    native.post(app.icon, native.TRAY_MESSAGE, 0, native.WM_LBUTTONUP)
    app.shows_window()
    app.close_window()
    native.wait_until(lambda: app.window is None, "the window goes away")
    assert not [w for w in native.windows_of(app.process.pid, native.DIALOG) if native.is_visible(w)]
    assert app.is_running()

    # Starting the app once more also brings it back.
    assert start().ends() == 0
    app.shows_window()
    with look_into(app) as page:
        assert page.ask("start_with_computer", on=False) is False
        assert app.icon is None
    assert not (home.own / "starts-with-the-computer").exists()
    app.close_window()
    assert app.ends() == 0
    assert names_that_start_with_windows() == before, "The real list of Windows was changed."


def test_the_computer_starts_it_quietly(start, home):
    home.own.mkdir()
    (home.own / "starts-with-the-computer").write_text("x")
    app = start("--background")
    native.wait_until(lambda: app.icon, "the icon is there")
    # Another start by the computer changes nothing.
    assert start("--background").ends() == 0
    assert app.window is None
    assert start().ends() == 0
    app.shows_window()


def test_the_menu_of_the_icon(start, home):
    home.own.mkdir()
    (home.own / "starts-with-the-computer").write_text("x")
    app = start("--background")
    icon = native.wait_until(lambda: app.icon, "the icon is there")
    # Windows knows the lines by their numbers: first the one that opens the window, then the one that quits.
    native.post(icon, native.WM_COMMAND, 1000)
    app.shows_window()
    assert app.is_running()
    native.post(icon, native.WM_COMMAND, 1001)
    assert app.ends() == 0

def test_without_an_icon_it_is_never_hidden(start):
    app = start("--background")
    app.shows_window()
    assert app.icon is None


def test_unsaved_text_is_not_lost(start, look_into):
    app = start()
    with look_into(app) as page:
        page.run("window.onbeforeunload = (event) => event.preventDefault()")
        app.close_window()
        question = native.dialog_of(app.process.pid)
        assert native.text_of(question) == "Throw away what you wrote?"
        # Closing it a second time asks no second question.
        native.post(app.window, native.WM_CLOSE)
        native.press(question, NO)
        page.page.wait_for_timeout(500)
        assert app.window and app.is_running()
        assert page.call("state")["phase"] == "new"
    app.close_window()
    native.press(native.dialog_of(app.process.pid), YES)
    assert app.ends() == 0


def test_a_page_that_hangs_can_be_closed(start, look_into):
    app = start()
    with look_into(app) as page:
        page.run("setTimeout(() => { for (;;) {} }, 100); 0")
        page.page.wait_for_timeout(300)
        app.close_window()
        assert app.ends() == 0


def test_the_window_comes_back_where_it_was(start):
    app = start()
    window = app.shows_window()
    native.move(window, 137, 91, 903, 707)
    app.close_window()
    assert app.ends() == 0
    again = start()
    assert native.place_of(again.shows_window()) == (137, 91, 903, 707)


@pytest.mark.parametrize("wish", ["dark", "light"])
def test_the_window_has_the_colors_that_the_person_chose(start, look_into, wish):
    app = start()
    with look_into(app) as page:
        page.set_up()
        assert "error" not in (page.call("settings.set", theme=wish) or {})
        dark = page.run("matchMedia('(prefers-color-scheme: dark)').matches")
        assert dark == (wish == "dark")
    app.close_window()
    app.ends()
    with look_into(start()) as page:
        assert page.run("matchMedia('(prefers-color-scheme: dark)').matches") == (wish == "dark")
