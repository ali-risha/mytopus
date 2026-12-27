"""Make the pictures of the repo again: the icon for the installers and the screenshots for the README, with invented data.

    python ui/tests/pictures.py
"""

import time
from pathlib import Path

from playwright.sync_api import sync_playwright

from tour import TO_KIT, Stop, click, fill, fold, link, sees
from window import launch

UI = Path(__file__).parent.parent
SCREENSHOTS = [
    Stop("home"),
    Stop("waiting", "#/waiting", (link("Check a page"), sees("This would change"))),
    Stop(
        "memory",
        "#/memory",
        (fill("Search your memory", "release"), sees("2 entries found"), link("Release day is Thursday"), fold("What changed"), sees("We publish on Fridays at 10:00.")),
    ),
    Stop("agents", "#/agents", (sees("Claude Code"),)),
    Stop("tasks", "#/tasks", (fold("Details"),)),
    Stop("recovery-kit", steps=TO_KIT, scene="new"),
]


def draw_icon(browser):
    page = browser.new_page(viewport={"width": 1024, "height": 1024})
    page.goto((UI / "app" / "icon.svg").as_uri())
    page.screenshot(path=UI / "icon-1024.png", omit_background=True)
    page.close()


def morning():
    """A time zone in which it is about ten o'clock now, because the invented data is from the last minutes and hours."""
    ahead = (22 - time.gmtime().tm_hour) % 24 - 12
    return f"Etc/GMT{-ahead:+d}"  # the sign is the other way round in these names


def take_screenshot(browser, stop):
    app = stop.visit(browser, reduced_motion="reduce", timezone_id=morning())
    # Just after a decision, the buttons wait a moment, so that nobody decides twice by mistake.
    app.until("!document.querySelector('main button:is(:disabled, [aria-disabled=true])')")
    app.page.mouse.move(0, 0)
    app.page.screenshot(path=UI / "screenshots" / f"{stop.name}.png")
    app.close()


if __name__ == "__main__":
    (UI / "screenshots").mkdir(exist_ok=True)
    with sync_playwright() as playwright, launch(playwright) as browser:
        draw_icon(browser)
        for stop in SCREENSHOTS:
            take_screenshot(browser, stop)
