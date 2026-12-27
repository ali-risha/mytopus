"""Windows, dialogs and the icon next to the clock, as Windows sees them.

Only messages to windows of the app that a test started itself. The mouse and the keyboard stay with the person.
"""

import ctypes
import time
from ctypes import wintypes

user32 = ctypes.WinDLL("user32", use_last_error=True)
Callback = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
user32.SendMessageTimeoutW.argtypes = [
    wintypes.HWND, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM, wintypes.UINT, wintypes.UINT, ctypes.c_void_p,
]
user32.PostMessageW.argtypes = [wintypes.HWND, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM]

DIALOG = "#32770"
TRAY = "tray_icon_app"

WM_CLOSE, WM_GETTEXT, WM_COMMAND, WM_LBUTTONUP = 0x10, 0x0D, 0x111, 0x202
EM_SETSEL, EM_REPLACESEL = 0xB1, 0xC2
BM_CLICK = 0xF5
# Presses a button of a message, by its number.
TDM_CLICK_BUTTON = 0x400 + 102
# What the system sends when somebody uses the icon next to the clock.
TRAY_MESSAGE = 6002
IDOK, IDCANCEL = 1, 2


def short_name(folder):
    """What old programs call a folder, for example JOHNSM~1."""
    path = ctypes.create_unicode_buffer(512)
    ctypes.windll.kernel32.GetShortPathNameW(str(folder), path, 512)
    return path.value.rpartition("\\")[2]


def text_of(window):
    text = ctypes.create_unicode_buffer(512)
    user32.GetWindowTextW(window, text, 512)
    return text.value


def is_dark(window):
    """Whether the bar of the window is dark."""
    answer = wintypes.BOOL()
    # The number stands for the "immersive dark mode".
    assert ctypes.windll.dwmapi.DwmGetWindowAttribute(window, 20, ctypes.byref(answer), 4) == 0
    return bool(answer)


def class_of(window):
    name = ctypes.create_unicode_buffer(256)
    user32.GetClassNameW(window, name, 256)
    return name.value


def windows_of(process, kind=None):
    """The top windows of a process, also the ones that nobody can see."""
    found = []

    def look(window, _):
        if process_of(window) == process and (kind is None or class_of(window) == kind):
            found.append(window)
        return True

    user32.EnumWindows(Callback(look), 0)
    return found


def process_of(window):
    process = wintypes.DWORD()
    user32.GetWindowThreadProcessId(window, ctypes.byref(process))
    return process.value


def processes_in(window):
    """The processes that draw something in this window."""
    found = {process_of(window)}

    def look(child, _):
        found.add(process_of(child))
        return True

    user32.EnumChildWindows(window, Callback(look), 0)
    return found


def children_of(window, kind):
    found = []

    def look(child, _):
        if class_of(child) == kind:
            found.append(child)
        return True

    user32.EnumChildWindows(window, Callback(look), 0)
    return found


def is_visible(window):
    return bool(user32.IsWindowVisible(window))


def is_minimized(window):
    return bool(user32.IsIconic(window))


def minimize(window):
    user32.ShowWindow(window, 6)


def place_of(window):
    place = wintypes.RECT()
    user32.GetWindowRect(window, ctypes.byref(place))
    return place.left, place.top, place.right - place.left, place.bottom - place.top


def move(window, left, top, width, height):
    # The last number: leave the order of the windows alone, and do not make this one active.
    user32.SetWindowPos(window, None, left, top, width, height, 0x4 | 0x10)


def post(window, message, first=0, second=0):
    assert user32.PostMessageW(window, message, first, second)


def write(field, text):
    """Write over what is in the field, like with the keyboard. If the text was only set, the dialog would not know that
    a person changed it. Then it still takes the name that it suggested, if Windows hides the endings of files."""
    buffer = ctypes.create_unicode_buffer(text)
    for message, first, second in ((EM_SETSEL, 0, -1), (EM_REPLACESEL, 1, ctypes.addressof(buffer))):
        user32.SendMessageTimeoutW(field, message, first, second, 2, 5000, None)
    assert content_of(field) == text, "The field does not take the text."


def wait_until(look, what, seconds=30):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        found = look()
        if found:
            return found
        time.sleep(0.05)
    raise AssertionError(f"It never happened: {what}")


def dialog_of(process, seconds=30):
    """The next dialog that the app shows."""
    seen = wait_until(lambda: [w for w in windows_of(process, DIALOG) if is_visible(w)], "a dialog", seconds)
    # A new dialog gets its fields a moment after it is there.
    time.sleep(0.5)
    return seen[0]


def is_gone(window):
    return not user32.IsWindow(window)


def press(dialog, number):
    """Press a button of a message."""
    post(dialog, TDM_CLICK_BUTTON, number)
    wait_until(lambda: is_gone(dialog), "the message goes away")


def field_of(dialog):
    """Where a person types a path in a dialog for files or folders. It comes a moment after the dialog."""
    fields = wait_until(lambda: [f for f in children_of(dialog, "Edit") if is_visible(f)], "the dialog has a field")
    return fields[0]


def choose_path(dialog, path):
    """Type a path into a dialog for files or folders, and press its main button until it has it."""
    field = field_of(dialog)
    write(field, str(path))
    post(dialog, WM_COMMAND, IDOK)
    # A dialog for folders only goes there at first. Then nothing but the name of the folder stays in the field.
    wait_until(lambda: is_gone(dialog) or content_of(field) == path.name, "the dialog knows the path")
    user32.PostMessageW(dialog, WM_COMMAND, IDOK, 0)
    wait_until(lambda: is_gone(dialog), "the dialog goes away")


def name_in(dialog):
    """The name that a dialog for files suggests."""
    return content_of(field_of(dialog))


def words_in(dialog):
    """What a simple message says."""
    return "\n".join(content_of(f) for f in children_of(dialog, "Static"))


def click(dialog, name):
    """Press a button of a simple message."""
    post(next(b for b in children_of(dialog, "Button") if content_of(b) == name), BM_CLICK)


def content_of(field):
    """The text in a field of another program."""
    text = ctypes.create_unicode_buffer(4096)
    user32.SendMessageTimeoutW(field, WM_GETTEXT, 4096, ctypes.addressof(text), 2, 5000, None)
    return text.value


def cancel(dialog):
    post(dialog, WM_COMMAND, IDCANCEL)
    wait_until(lambda: is_gone(dialog), "the dialog goes away")
