"""The app in a browser window that nobody sees, with short words for what a person does and sees there."""

import os
import re

from playwright.sync_api import expect

from mock.data import SCENES
from mock.server import Server

# `msedge` or `chrome` is the one that is installed on this computer. `chromium`, `firefox` and `webkit` are the ones that
# Playwright downloads. The last one shows pages like Safari, and like the desktop app on a Mac and on Linux.
BROWSER = os.environ.get("MYTOPUS_UI_BROWSER", "msedge" if os.name == "nt" else "chromium")

# The browser works as if the computer was so many times slower. This finds what only holds on a fast one.
SLOWNESS = float(os.environ.get("MYTOPUS_UI_SLOWNESS", "1"))

IS_CHROMIUM = BROWSER not in ("firefox", "webkit")
# So many looks in a row without a request mean that the page has everything. The others need longer to check a proof.
QUIET = 2 if IS_CHROMIUM else 6
# Firefox counts the space at the end of a broken line, which nobody sees, so far into the edge.
SPACE = 8 if BROWSER == "firefox" else 2

# The browser writes these lines itself. Every error of the program is in `problems` too, where check() looks at it.
FROM_BROWSER = re.compile(
    r"Failed to load resource: the server responded with a status of (?:400|401|500) |"
    # The tests ask for something before Firefox has painted the page.
    r"\[JavaScript Warning: \"Layout was forced before the page was fully loaded|"
    # WebKit on Windows has taken a connection that the server had just closed. It asks once more by itself.
    r"Failed to load resource: (?:Send failed since rewinding of the data stream failed|Failed sending data to the peer|Server returned nothing \(no headers, no data\))$"
)
NO_ANSWER = "Failed to load resource: net::ERR_EMPTY_RESPONSE"
PLACE_WITHOUT_VALUE = re.compile(r"\{\w+\}")

# A pretend language that is written from right to left: every text of the app is longer and has marks around it.
MARKS = "«»·"
LANGUAGES = """
export const LANGUAGES = {
  en: { name: 'English', dir: 'ltr', load: () => import('./en.js') },
  he: { name: 'Marked', dir: 'rtl', load: () => import('./marked.js') },
};
"""
MARKED = """
import texts from './en.js';
const mark = (text) => `«${text}${'·'.repeat(Math.min(12, Math.ceil(text.length * 0.4)))}»`;
const markAll = (all) => Object.fromEntries(Object.entries(all).map(([key, text]) => [key, typeof text === 'string' ? mark(text) : markAll(text)]));
export default markAll(texts);
"""

# What is wrong with the page as it is now. A box that scrolls or cuts by itself may have wide things in it.
IS_TIDY = """(space) => {
  const width = document.documentElement.clientWidth;
  const wrong = [];
  const name = (node) => `${node.tagName.toLowerCase()}.${node.className} “${node.textContent.slice(0, 40)}”`;
  const isForeign = (node) =>
    /^(script|iframe|object|embed|style|svg|link|base|video|audio)$/i.test(node.tagName) ||
    (node.tagName === 'A' && !node.getAttribute('href').startsWith('#/')) ||
    (node.tagName === 'IMG' && !/^(icon-small|art\\/[a-z]+)\\.svg$|^data:image\\/svg/.test(node.getAttribute('src'))) ||
    [...node.attributes].some((attribute) => attribute.name.startsWith('on') || (attribute.name === 'style' && node !== document.documentElement));
  const look = (node, isCut) => {
    const box = node.getBoundingClientRect();
    if (isForeign(node)) wrong.push(`foreign: ${name(node)}`);
    const { overflowX, display, position, whiteSpace } = getComputedStyle(node);
    // An empty box between others makes the gap there twice as large.
    const isInARow = /grid|flex/.test(getComputedStyle(node.parentElement).display) && !/absolute|fixed/.test(position);
    if (isInARow && !node.hasChildNodes() && (box.width === 0 || box.height === 0) && node.checkVisibility()) {
      wrong.push(`empty: ${name(node)} in ${name(node.parentElement)}`);
    }
    if (!isCut && box.width > 1 && box.height > 1) {
      if (box.right > width + 1 || box.left < -1) wrong.push(`${Math.round(box.left)} to ${Math.round(box.right)}: ${name(node)}`);
      // A little into the empty edge of the box around it is all right.
      const room = Math.max(whiteSpace === 'pre-wrap' ? space : 2, node.parentElement.getBoundingClientRect().width - box.width);
      // The text in a field scrolls, whatever the browser says about it.
      if (overflowX === 'visible' && display !== 'inline' && node.tagName !== 'INPUT' && node.scrollWidth > node.clientWidth + room) wrong.push(`${node.scrollWidth - node.clientWidth} too wide: ${name(node)}`);
    }
    for (const child of node.children) look(child, isCut || overflowX !== 'visible');
  };
  if (document.documentElement.scrollWidth > width) wrong.push(`The page is ${document.documentElement.scrollWidth} wide.`);
  look(document.body, false);
  return wrong.slice(0, 6);
}"""

expect.set_options(timeout=6_000)


def launch(playwright):
    if BROWSER == "firefox":
        # A test may look into the clipboard. The others have a permission for that, see allow_clipboard().
        return playwright.firefox.launch(headless=True, firefox_user_prefs={"dom.events.testing.asyncClipboard": True})
    if BROWSER in ("chromium", "webkit"):
        return getattr(playwright, BROWSER).launch(headless=True)
    return playwright.chromium.launch(channel=BROWSER, headless=True)


def in_the_background(app):
    """For `prepare`: the page believes that nobody sees it. So it asks for the state only every 20 seconds, and not just
    in the moment between two steps of a test."""
    app.page.add_init_script("Object.defineProperty(document, 'hidden', { get: () => true })")


class Held:
    """Requests that wait on their way to the program, in the order in which the page has sent them. So a test can look at
    the page meanwhile, and decide what arrives first, and which answer.
    """

    def __init__(self, app, method):
        self.app = app
        self.requests = []
        self.answers = {}
        self.is_over = False
        app.page.route(f"**/api/{method}", self.keep)

    def keep(self, route):
        if self.is_over:
            route.continue_()
            return
        # settle() would wait for it for ever.
        self.app.running.discard(route.request)
        self.requests.append(route)

    def wait_for(self, count):
        """Until there are so many."""
        for _ in range(120):
            if len(self.requests) >= count:
                return
            self.app.page.wait_for_timeout(50)
        raise AssertionError(f"There are {len(self.requests)} requests and not {count}.")

    def arrive(self, number):
        """The program gets this one, but the page does not hear the answer yet."""
        self.answers[number] = self.requests[number].fetch()

    def answer(self, number):
        """Now the page hears it."""
        self.requests[number].fulfill(response=self.answers[number])

    def let_go(self):
        """All that still wait, and from now on nothing waits any more."""
        self.is_over = True
        for number, request in enumerate(self.requests):
            if number not in self.answers:
                request.continue_()


class App:
    """`scene` names the invented data. `prepare(app)` can change the program or the page before it opens.

    With `is_marked`, the app speaks the pretend language with the marks.
    """

    is_marked = False

    def __init__(self, browser, scene, *, width=1280, height=800, theme="light", is_marked=False, prepare=None, start=True, **options):
        self.scene = scene
        self.program = SCENES[scene]()
        self.server = Server(self.program).__enter__()
        self.is_marked = is_marked
        if is_marked:
            self.server.extra = {"/strings/languages.js": LANGUAGES, "/strings/marked.js": MARKED}
            self.program.settings["language"] = "he"
            options = {"locale": "he-IL", **options}
        self.console, self.errors, self.outside, self.questions = [], [], [], []
        self.expected = set()
        self.was_silent = False
        self.running = set()
        options = {"locale": "en-GB", "timezone_id": "Europe/Lisbon", **options}
        self.context = browser.new_context(viewport={"width": width, "height": height}, color_scheme=theme, **options)
        self.context.set_default_timeout(6_000)
        self.context.on("request", self.on_request)
        self.context.on("request", self.running.add)
        self.context.on("requestfinished", self.running.discard)
        self.context.on("requestfailed", self.running.discard)
        self.page = self.context.new_page()
        if SLOWNESS > 1:
            self.context.new_cdp_session(self.page).send("Emulation.setCPUThrottlingRate", {"rate": SLOWNESS})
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
        # The very first page takes much longer than anything else when the computer is busy.
        self.page.goto(self.server.address, timeout=30_000)
        self.page.locator("h1").first.wait_for(timeout=30_000)
        if path:
            self.go(path)

    def close(self):
        self.context.close()
        self.server.__exit__(None, None, None)

    # ---- what a person does ----

    def go(self, path):
        self.page.evaluate("path => { location.hash = path }", path)

    def named(self, name, exact=True):
        """How to look for a text of the app, or for a foreign one. The marks can be anywhere in it."""
        if not self.is_marked or isinstance(name, re.Pattern):
            return name
        signs = f"[{MARKS}]*"
        pattern = signs + signs.join(re.escape(sign) for sign in name) + signs
        return re.compile(f"^{pattern}$" if exact else pattern)

    def button(self, name, exact=True):
        return self.page.get_by_role("button", name=self.named(name, exact), exact=exact)

    def click(self, name, exact=True):
        self.button(name, exact).click()

    def not_now(self):
        """Connect no agent. This button moves aside when the one before it says how many there are."""
        expect(self.page.locator("form button[type=submit]")).to_be_enabled()
        self.click("Not now")

    def try_again(self):
        """Press the button and wait for the answer, so that what the test does next can't get in between."""
        again = self.button("Try again")
        again.click()
        expect(again.and_(self.page.locator("[aria-busy=true]"))).to_have_count(0)

    def link(self, name, exact=True):
        return self.page.get_by_role("link", name=self.named(name, exact), exact=exact)

    def fold(self, name):
        """Something that is folded away."""
        return self.page.locator("summary", has_text=self.named(name, exact=False))

    def field(self, label):
        return self.page.get_by_label(self.named(label), exact=True)

    def tick(self, label):
        self.field(label).check()

    def answer(self, computer, text):
        """Say what has become of an old computer."""
        self.page.get_by_role("group", name=computer, exact=True).get_by_label(self.named(text), exact=True).check()

    def press(self, *keys):
        """Like click(), Enter waits until the button is ready. A person sees that too."""
        for key in keys:
            if key == "Enter":
                self.until("document.activeElement.getAttribute('aria-disabled') !== 'true'")
            # Safari only goes to links with the second one, unless the person changes that in its settings.
            self.page.keyboard.press(key.replace("Tab", "Alt+Tab") if BROWSER == "webkit" else key)

    def allow_clipboard(self):
        """For `prepare`: the page may use the clipboard, and the test may look into it."""
        if BROWSER != "firefox":
            allowed = ["clipboard-read", "clipboard-write"] if IS_CHROMIUM else ["clipboard-read"]
            self.context.grant_permissions(allowed, origin=self.server.origin)

    def look(self):
        """Let the page ask for the state now and not only after some seconds."""
        self.page.evaluate("document.dispatchEvent(new Event('visibilitychange'))")

    def becomes(self, phase):
        """The program can't be used as before from now on, or it can again, and the page hears it. First, the page gets the answers
        that it still waits for.
        """
        self.settle()
        self.program.phase = phase
        self.look()

    def until(self, source, arg=None):
        """Wait until an expression of the page is true. The policy of the page does not allow the way of Playwright."""
        for _ in range(120):
            if self.page.evaluate(source, arg):
                return
            self.page.wait_for_timeout(50)
        raise AssertionError(f"It never became true: {source}")

    def hold_the_clock(self):
        """No time passes in the page any more, only with `page.clock.run_for()`. So a test can look at a short moment."""
        self.page.clock.install()
        self.page.clock.pause_at(self.page.evaluate("Date.now()") + 1000)

    def settle(self):
        """Wait until the page has all its data."""
        quiet = 0
        for _ in range(1000):
            self.page.wait_for_timeout(30)
            quiet = 0 if self.running else quiet + 1
            if quiet == QUIET:
                return
        raise AssertionError(f"These requests never end: {[request.url for request in self.running]}")

    # ---- what a person sees ----

    @property
    def main(self):
        return self.page.locator("main")

    @property
    def dialog(self):
        return self.page.get_by_role("dialog")

    def title(self, text):
        expect(self.page.locator("h1").filter(visible=True).first).to_have_text(self.named(text))

    def sees(self, *texts):
        for text in texts:
            expect(self.page.get_by_text(self.named(text, exact=False)).filter(visible=True).first).to_be_visible()

    def misses(self, *texts):
        for text in texts:
            expect(self.page.get_by_text(text).filter(visible=True)).to_have_count(0)

    def news(self, text):
        expect(self.page.locator("#news li").filter(has_text=text).first).to_be_visible()

    def focused(self):
        """What a screen reader would name: the label of what has the focus. Nothing if it is not in the page, for example
        between the last control of a dialog and the first one, where the browser has its own."""
        return self.page.evaluate(
            """() => {
              const node = document.activeElement;
              if (node === document.body) return '';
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

    def is_tidy(self):
        """Nothing sticks out at the sides, so nobody has to scroll sideways, and nothing foreign is in the page."""
        wrong = self.page.evaluate(IS_TIDY, SPACE)
        assert wrong == [], f"{self.page.url.split('/', 3)[3]}: {wrong}"

    # ---- what the program got ----

    def expects(self, *methods):
        """Errors of these methods are part of the test. Two more words: "refused" for requests without the right proof, and
        "places" for foreign texts that look like a text of ours without its value.
        """
        self.expected.update(methods)

    def hold(self, method):
        """From now on, what the page asks with this method waits until the test lets it go."""
        return Held(self, method)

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

    def is_expected(self, method, code):
        # An open page can ask once more for what was erased a moment ago, before it hears that this worked.
        name, _, what = method.partition(".")
        was_erased = (what, code) == ("get", "not_found") and self.program.called(f"{name}.erase") != []
        return was_erased or method in self.expected

    def check(self):
        """Nothing went wrong that the test did not expect."""
        assert self.program.complaints == []
        assert [problem for problem in self.program.problems if not self.is_expected(*problem)] == []
        assert "refused" in self.expected or self.server.refused == []
        assert self.errors == []
        lines = [line for line in self.console if not FROM_BROWSER.match(line)]
        assert [line for line in lines if not (self.was_silent and line == NO_ANSWER)] == []
        assert self.outside == []
        assert set(self.questions) <= {"beforeunload"}
        assert self.page.evaluate("window.hacked ?? null") is None
        if not self.scene.startswith("hostile") and "places" not in self.expected:
            assert PLACE_WITHOUT_VALUE.findall(self.page.locator("body").inner_text()) == []
