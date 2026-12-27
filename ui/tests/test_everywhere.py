"""What has to be true on every screen and in every dialog, in every size, in both themes and in both directions.

Each screen of the tour is opened once, then all tests look at it.
"""

import pytest

from tour import TOUR
from window import App

NORMAL = {"width": 1280, "height": 800}
SIZES = [(1280, 800), (1920, 1080), (720, 520), (380, 640), (320, 480)]


@pytest.fixture(scope="module", params=TOUR, ids=lambda stop: stop.name)
def opened(browser, request):
    app = request.param.visit(browser)
    yield app
    try:
        app.check()
    finally:
        app.close()


@pytest.fixture
def screen(opened) -> App:
    """The page of this stop. Afterwards it looks as before."""
    yield opened
    opened.page.set_viewport_size(NORMAL)
    opened.page.emulate_media(color_scheme="light", reduced_motion="no-preference")
    opened.page.evaluate("document.documentElement.dir = 'ltr'; document.documentElement.style.fontSize = ''")


@pytest.mark.parametrize("size", SIZES, ids=lambda size: f"{size[0]}x{size[1]}")
def test_size(screen, size):
    screen.page.set_viewport_size({"width": size[0], "height": size[1]})
    screen.is_tidy()


@pytest.mark.parametrize("width", [1280, 720])
def test_large_text(screen, width):
    """The person made the text twice as large."""
    screen.page.set_viewport_size({"width": width, "height": 800})
    screen.page.evaluate("document.documentElement.style.fontSize = '200%'")
    screen.is_tidy()


@pytest.mark.parametrize("width", [1280, 380])
def test_right_to_left(screen, width):
    screen.page.set_viewport_size({"width": width, "height": 800})
    screen.page.evaluate("document.documentElement.dir = 'rtl'")
    screen.is_tidy()


@pytest.mark.parametrize("theme", ["light", "dark"])
@pytest.mark.parametrize("width", [1280, 380])
def test_accessible(screen, axe, theme, width):
    """The rules of WCAG that a program can check, and the good habits that axe knows."""
    screen.page.set_viewport_size({"width": width, "height": 800})
    screen.page.emulate_media(color_scheme=theme, reduced_motion="reduce")  # no colours that are still changing
    screen.page.evaluate(axe)
    found = screen.page.evaluate("axe.run(document, { resultTypes: ['violations'] }).then(({ violations }) => violations)")
    wrong = [f"{rule['id']}: {node['html'][:160]} ({node['failureSummary']})" for rule in found for node in rule["nodes"]]
    assert wrong == []


# The next Tab goes to the first control of the page, or of the dialog that is open.
TO_THE_START = """() => {
  const start = document.querySelector('dialog[open]') ?? document.getElementById('app');
  start.tabIndex = -1;
  start.focus({ preventScroll: true });
  start.removeAttribute('tabindex');
}"""

FOCUSED = """() => {
  const node = document.activeElement;
  if (!node || node === document.body || node === document.documentElement) return null;
  // In a field for a date, Tab goes from the day to the month, the year and the calendar.
  const isStillThere = node.type === 'date' && node === window.lastVisited;
  const isAgain = node.dataset.visited === 'yes' && !isStillThere;
  node.dataset.visited = 'yes';
  window.lastVisited = node;
  const seen = node.matches('input[type=radio], input[type=checkbox]') ? node.closest('label') ?? node : node;
  const box = seen.getBoundingClientRect();
  const middle = [box.left + Math.min(box.width / 2, 40), box.top + Math.min(box.height / 2, 12)];
  const top = document.elementFromPoint(...middle);
  // The link of a row or a card has its ring around all of it, on an ::after that covers it.
  const hasRing = (one) => [null, '::after'].some((part) => {
    const { outlineStyle, outlineWidth } = getComputedStyle(one, part);
    return outlineStyle !== 'none' && parseFloat(outlineWidth) >= 2;
  });
  return {
    isAgain,
    name: `${node.tagName.toLowerCase()}.${node.className} “${(node.getAttribute('aria-label') ?? node.labels?.[0]?.innerText ?? node.innerText ?? '').slice(0, 50)}”`,
    isInView: box.width > 0 && box.height > 0 && box.bottom > 0 && box.top < innerHeight,
    isCovered: !top || !(seen.contains(top) || top.contains(node)),
    hasRing: hasRing(node) || hasRing(seen) || (node.parentElement && hasRing(node.parentElement)),
  };
}"""

NOT_VISITED = """() => {
  const inside = document.querySelector('dialog[open]') ?? document.getElementById('app');
  const all = [...inside.querySelectorAll('a[href], button, input, select, textarea, summary, [tabindex="0"]')];
  const wrong = all.filter((node) => {
    if (node.dataset.visited || node.disabled || !node.checkVisibility({ visibilityProperty: true })) return false;
    // Tab goes to one radio button of a group, the arrow keys to the others.
    if (node.type === 'radio') return ![...document.getElementsByName(node.name)].some((one) => one.dataset.visited);
    return true;
  });
  for (const node of document.querySelectorAll('[data-visited]')) delete node.dataset.visited;
  return wrong.map((node) => `${node.tagName.toLowerCase()}.${node.className} “${node.innerText}”`);
}"""


@pytest.mark.parametrize("width", [1280, 380])
def test_focus(screen, width):
    """With the Tab key, everything can be reached. It is in view then, not covered, and one can see that it has the focus."""
    screen.page.set_viewport_size({"width": width, "height": 800})
    screen.page.evaluate(TO_THE_START)
    wrong = []
    for _ in range(200):
        screen.press("Tab")
        now = screen.page.evaluate(FOCUSED)
        if now is None or now["isAgain"]:
            break
        if not now["isInView"] or now["isCovered"] or not now["hasRing"]:
            wrong.append(now)
    left = screen.page.evaluate(NOT_VISITED)
    assert wrong == []
    assert left == []


def test_icons(screen):
    """Every sign is really there. A missing picture would only be an empty place."""
    missing = screen.page.evaluate(
        """() => [...document.querySelectorAll('.icon')]
          .filter((node) => {
            const { maskImage, webkitMaskImage } = getComputedStyle(node);
            return !/url\\(/.test(maskImage || webkitMaskImage);
          })
          .map((node) => node.className)"""
    )
    assert missing == []
