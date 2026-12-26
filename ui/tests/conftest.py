"""What the tests share. The ones without a browser also run where Playwright is not installed.

MYTOPUS_UI_BROWSER chooses the browser, see window.py. MYTOPUS_AXE is the path of axe.min.js for the check of accessibility.
"""

import os
from pathlib import Path

import pytest

# So that a failed check in there says what it found.
pytest.register_assert_rewrite("window")


@pytest.fixture(scope="session")
def browser():
    from playwright.sync_api import sync_playwright

    from window import launch

    with sync_playwright() as playwright:
        browser = launch(playwright)
        yield browser
        browser.close()


@pytest.fixture
def open_app(browser):
    """Opens the app with one of the invented sets of data. After the test, nothing may have gone wrong unnoticed."""
    from window import App

    opened = []

    def open_one(scene="friendly", path="", **options):
        app = App(browser, scene, **options)
        opened.append(app)
        if path:
            app.go(path)
        return app

    yield open_one
    try:
        for app in opened:
            app.check()
    finally:
        for app in opened:
            app.close()


@pytest.fixture
def app(open_app):
    """The app after some weeks of use, with friendly data."""
    return open_app()


@pytest.fixture(scope="session")
def axe():
    """The source of axe-core. It is not part of this repo."""
    path = Path(os.environ.get("MYTOPUS_AXE", "axe.min.js"))
    if not path.is_file():
        pytest.skip("axe-core is missing. Download axe.min.js and name its path in MYTOPUS_AXE, see ui/README.md.")
    return path.read_text(encoding="utf-8")
