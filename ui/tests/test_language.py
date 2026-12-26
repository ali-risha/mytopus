"""All texts can be translated, into languages with longer words and into those that are written from right to left.

In a pretend language, every text of the app has marks around it. A text without marks is not in the file with the texts.
"""

import pytest

from tour import TOUR
from window import MARKS, App

# Foreign texts have dir="auto". Keys, codes, commands and addresses have dir="ltr", because they are the same in every
# language. Numbers and times come from the browser, in Hebrew here.
WITHOUT_MARKS = """([marks, foreign]) => {
  const isMarked = (text) => [...marks].some((mark) => text.includes(mark));
  const isWord = (text) => /\\p{L}{2}/u.test(text) && !/\\p{Script=Hebrew}|^U\\+|^[\\d.]+ .?B$/u.test(text) && !foreign.includes(text.trim());
  const wrong = [];
  const look = (node) => {
    if (!node.checkVisibility({ visibilityProperty: true })) return;
    for (const name of ['aria-label', 'title', 'alt', ...(node.dir === 'ltr' ? [] : ['placeholder'])]) {
      const text = node.getAttribute(name) ?? '';
      if (isWord(text) && !isMarked(text)) wrong.push(`${name}: ${text}`);
    }
    if (node.dir === 'auto' || node.dir === 'ltr') return;
    const own = [...node.childNodes].filter((child) => child.nodeType === Node.TEXT_NODE).map((child) => child.data).join('');
    if (isWord(own) && !isMarked(own)) wrong.push(own);
    for (const child of node.children) look(child);
  };
  look(document.body);
  if (!isMarked(document.title)) wrong.push(`the title of the window: ${document.title}`);
  return wrong;
}"""


@pytest.fixture(scope="module", params=TOUR, ids=lambda stop: stop.name)
def opened(browser, request):
    app = request.param.visit(browser, is_marked=True)
    yield app
    try:
        app.check()
    finally:
        app.close()


def test_every_text_has_marks(opened: App):
    program = opened.program
    foreign = [area["title"] for area in program.areas] + [agent["name"] for agent in program.agents] + ["English", "Marked"]
    assert opened.page.evaluate("[document.documentElement.lang, document.documentElement.dir]") == ["he", "rtl"]
    assert opened.page.evaluate(WITHOUT_MARKS, [MARKS, foreign]) == []


@pytest.mark.parametrize("width", [1280, 720, 380])
def test_long_texts(opened: App, width):
    opened.page.set_viewport_size({"width": width, "height": 800})
    opened.is_tidy()
