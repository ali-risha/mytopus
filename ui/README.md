# The screens of Mytopus

Plain HTML, CSS and JavaScript modules. There is no framework and no build step, and nothing is ever loaded from the
internet. The desktop app and the page in the browser show the same files.

| Where | What |
|---|---|
| `app/main.js` | Starts the app and decides what is shown: the first start, the screens, or why it can't go on |
| `app/bridge.js` | The only file that talks to the program: `call(method, params)`, see [docs/app-api.md](../docs/app-api.md) |
| `app/screens/` | One file for each screen |
| `app/lib/` | What the screens share: `dom.js` builds the page, `live.js` notices changes, `theirs.js` shows foreign texts |
| `app/css/` | `tokens.css` and `dark.css` have all colours and sizes, the other files only use them |
| `app/strings/` | All texts |
| `tests/` | The tests, and a pretend program with invented data. Nothing of it is in the app |

## Look at the screens

Only Python 3.12 or newer is needed. The page works like the real one, but with invented data:

    python ui/tests/serve.py           # after some weeks of use
    python ui/tests/serve.py new       # the first start
    python ui/tests/serve.py hostile   # names and texts that attack the page

## Rules that keep it safe

Every title, text, path and name can come from somebody who wants to do harm.

- The page is only built with `h()` from `lib/dom.js`. It knows a fixed list of tags and attributes, and never makes
  HTML from a text.
- Foreign texts are shown with `theirs()` or `say()`. They keep their own direction, and characters that nobody can see
  become small boxes with a name.
- No inline scripts, styles or handlers, and no address outside: the policy is in `tests/mock/server.py`.
- Recovery keys, codes and passwords are never stored or logged, and leave the page when their step is over.
- In a browser, the page and the program prove to each other who they are with every request, and never send the key.
  The two sides of that are `app/bridge.js` and `crates/cli/src/page.rs`.
- Use the words of the table in [docs/design.md](../docs/design.md). All texts are in `strings/en.js`.

## Run the tests

    python -m venv .venv
    .venv/bin/pip install -r ui/tests/requirements.txt
    .venv/bin/playwright install chromium
    .venv/bin/python -m pytest ui/tests

On Windows, the folder is called `.venv\Scripts`, and the third line is not needed: the tests use the Edge that is
there. No window opens.

| Variable | What it does |
|---|---|
| `MYTOPUS_UI_BROWSER` | `chromium` is the browser that Playwright downloads. `msedge` or `chrome` is an installed one. `firefox` and `webkit`, the engine of Safari, need `playwright install firefox webkit` first |
| `MYTOPUS_UI_SLOWNESS` | A number such as `6`: the browser works as if the computer was so many times slower. This finds what only holds on a fast one |
| `MYTOPUS_AXE` | The path of `axe.min.js` for the check of accessibility. It is in the npm package `axe-core` and on its release page. Without it, these tests are skipped |
| `MYTOPUS_SCREENS` | The path of the built program for `test_real_program.py`, `test_real_screens.py` and `test_address.py`. See there |

`tests/tour.py` lists every screen and dialog. Add new ones there: then they are checked in all window sizes, light and
dark, with large text, from right to left, with the keyboard, and with longer texts.

`python ui/tests/pictures.py` makes `icon-1024.png` and the pictures in `screenshots/` again.

## Add a language

1. Copy `app/strings/en.js`, for example to `de.js`, and translate the texts on the right. Leave `{name}` as it is, that
   is where a value goes. A text that depends on a number needs one form for each
   [plural category](https://www.unicode.org/cldr/charts/latest/supplemental/language_plural_rules.html) of the
   language.
2. Add a line to `app/strings/languages.js`, with the name of the language in the language itself.
3. Run `test_lib.py`. It finds missing texts, missing plural forms and lost values.

A text that is missing is shown in English. Dates and numbers come from the browser. Messages of the program itself, for
example why something did not work, are not in these files yet.
