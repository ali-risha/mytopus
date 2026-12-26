"""The app in a browser window that nobody sees, with short words for what a person does and sees there."""

import re

from playwright.sync_api import expect

from mock.data import SCENES
from mock.server import Server

# The browser writes these lines itself. Every error of the program is in `problems` too, where check() looks at it.
FROM_BROWSER = re.compile(r"Failed to load resource: the server responded with a status of 40[01] ")
NO_ANSWER = "Failed to load resource: net::ERR_EMPTY_RESPONSE"
PLACE_WITHOUT_VALUE = re.compile(r"\{\w+\}")

expect.set_options(timeout=6_000)


class App:
    """`scene` names the invented data. `prepare(app)` can change the program or the page before it opens."""

    def __init__(self, browser, scene, *, width=1280, height=800, theme="light", prepare=None, start=True, **options):
        self.scene = scene
        self.program = SCENES[scene]()
        self.server = Server(self.program).__enter__()
        self.console, self.errors, self.outside, self.questions = [], [], [], []
        self.expected = set()
        self.was_silent = False
        options = {"locale": "en-GB", "timezone_id": "Europe/Lisbon", **options}
        self.context = browser.new_context(viewport={"width": width, "height": height}, color_scheme=theme, **options)
        self.context.set_default_timeout(6_000)
        self.context.on("request", self.on_request)
        self.page = self.context.new_page()
        self.page.on("console", lambda message: self.console.append(message.text))
        self.page.on("pageerror", lambda error: self.errors.append(str(error)))
        self.page.on("dialog", self.on_question)
        if prepare:
            prepare(self)
        if start:
            self.start()

    def on_request(self, request):
        # The last two are pages of the browser itself, for example its list of downloads.
        if not request.url.startswith((self.server.origin, "data:", "blob:", "edge://", "chrome://")):
            self.outside.append(request.url)

    def on_question(self, dialog):
        """A question of the browser itself. The app only ever asks whether a page with unsaved text may be left."""
        self.questions.append(dialog.type)
        dialog.accept()

    def start(self, path=""):
        """Open the address that the program gives to the browser, then the screen."""
        self.page.goto(self.server.address)
        self.page.locator("h1").first.wait_for()
        if path:
            self.go(path)

    def close(self):
        self.context.close()
        self.server.__exit__(None, None, None)

    # ---- what a person does ----

    def go(self, path):
        self.page.evaluate("path => { location.hash = path }", path)

    def button(self, name, exact=True):
        return self.page.get_by_role("button", name=name, exact=exact)

    def click(self, name, exact=True):
        self.button(name, exact).click()

    def link(self, name, exact=True):
        return self.page.get_by_role("link", name=name, exact=exact)

    def fold(self, name):
        """Something that is folded away."""
        return self.page.locator("summary", has_text=name)

    def field(self, label):
        return self.page.get_by_label(label, exact=True)

    def tick(self, label):
        self.page.get_by_label(label, exact=True).check()

    def press(self, *keys):
        for key in keys:
            self.page.keyboard.press(key)

    def look(self):
        """Let the page ask for the state now and not only after some seconds."""
        self.page.evaluate("document.dispatchEvent(new Event('visibilitychange'))")

    def until(self, source, arg=None):
        """Wait until an expression of the page is true. The policy of the page does not allow the way of Playwright."""
        for _ in range(120):
            if self.page.evaluate(source, arg):
                return
            self.page.wait_for_timeout(50)
        raise AssertionError(f"It never became true: {source}")

    # ---- what a person sees ----

    @property
    def main(self):
        return self.page.locator("main")

    @property
    def dialog(self):
        return self.page.get_by_role("dialog")

    def title(self, text):
        expect(self.page.locator("h1").filter(visible=True).first).to_have_text(text)

    def sees(self, *texts):
        for text in texts:
            expect(self.page.get_by_text(text).filter(visible=True).first).to_be_visible()

    def misses(self, *texts):
        for text in texts:
            expect(self.page.get_by_text(text).filter(visible=True)).to_have_count(0)

    def news(self, text):
        expect(self.page.locator("#news li").filter(has_text=text).first).to_be_visible()

    def focused(self):
        """What a screen reader would name: the label of what has the focus."""
        return self.page.evaluate(
            """() => {
              const node = document.activeElement;
              return (node.getAttribute('aria-label') ?? node.labels?.[0]?.innerText ?? node.innerText ?? '').trim();
            }"""
        )

    def has_focus(self, name):
        """The focus comes to the thing with this label."""
        for _ in range(60):
            if self.focused() == name:
                return
            self.page.wait_for_timeout(50)
        raise AssertionError(f"“{self.focused()}” has the focus, not “{name}”.")

    # ---- what the program got ----

    def expects(self, *methods):
        """Errors of these methods are part of the test. Two more words: "refused" for requests without the right password,
        and "places" for foreign texts that look like a text of ours without its value.
        """
        self.expected.update(methods)

    def silence(self, is_silent=True):
        """The program does not answer any more, as if it was closed."""
        self.was_silent = True
        self.server.is_silent = is_silent

    def asked(self, method, times=1):
        """The newest request for this method. Waits until there were so many."""
        for _ in range(120):
            calls = self.program.called(method)
            if len(calls) >= times:
                return calls[-1]
            self.page.wait_for_timeout(50)
        raise AssertionError(f"{method} was called {len(self.program.called(method))} times, not {times}.")

    def item(self, title):
        """The id of the entry with this title."""
        return next(i for i, one in self.program.items.items() if self.program.shown(one)["title"] == title)

    def is_nowhere(self, secret):
        """A key or password is not in the page, not in its fields, not in the address and not stored."""
        found = self.page.evaluate(
            """secret => {
              const places = {
                page: document.documentElement.outerHTML,
                fields: [...document.querySelectorAll('input, textarea')].map((field) => field.value).join('\\n'),
                address: location.href,
                storage: JSON.stringify([{ ...localStorage }, { ...sessionStorage }]),
                history: JSON.stringify(history.state),
              };
              return Object.keys(places).filter((name) => places[name].includes(secret));
            }""",
            secret,
        )
        assert found == []
        assert [line for line in self.console if secret in line] == []

    # ---- after every test ----

    def check(self):
        """Nothing went wrong that the test did not expect."""
        assert self.program.complaints == []
        assert [problem for problem in self.program.problems if problem[0] not in self.expected] == []
        assert "refused" in self.expected or self.server.refused == []
        assert self.errors == []
        lines = [line for line in self.console if not FROM_BROWSER.match(line)]
        assert [line for line in lines if not (self.was_silent and line == NO_ANSWER)] == []
        assert self.outside == [], self.outside
        assert set(self.questions) <= {"beforeunload"}
        assert self.page.evaluate("window.hacked ?? null") is None
        if not self.scene.startswith("hostile") and "places" not in self.expected:
            assert PLACE_WITHOUT_VALUE.findall(self.page.locator("body").inner_text()) == []
