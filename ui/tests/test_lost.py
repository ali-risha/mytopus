"""A computer is lost, stolen or not known: removing it, getting this one back in, and a new brain when nothing else helps."""

import datetime
import re

import pytest
from playwright.sync_api import expect

from mock.data import NEW_COMPUTER, quarrel
from mock.program import HOUR, Problem
from test_states import CODE

PASSWORD = "First change the password of your storage"
WHEN = "Since when is it gone?"
BACK_IN = "Get this computer back in"
RENEW = "Start a new brain with everything in it"
REMOVED = "This computer was removed"
CONTESTED = "This computer is shut out until you decide"
CHANGED = "That is done, go on"
OLD, LOST, UNKNOWN = "I don’t use it any more", "It was lost or stolen", "I don’t know this computer"


class Lisbon(datetime.tzinfo):
    """Where the browser of the tests is. Windows does not know the time zones by their names."""

    def utcoffset(self, when):
        return datetime.timedelta(hours=1) if self.is_summer(when.replace(tzinfo=None)) else datetime.timedelta()

    dst = utcoffset

    @staticmethod
    def is_summer(when):
        """From the last Sunday of March to the last one of October, at one o'clock."""
        ends = [datetime.datetime(when.year, month, 31, 1) for month in (3, 10)]
        begin, end = (day - datetime.timedelta(days=(day.weekday() + 1) % 7) for day in ends)
        return begin <= when < end


def day(days_ago):
    """A day as a field for it wants it, and when it begins where the browser is."""
    date = datetime.datetime.now(Lisbon()).date() - datetime.timedelta(days=days_ago)
    start = datetime.datetime.combine(date, datetime.time(), Lisbon())
    return date.isoformat(), int(start.timestamp() * 1000)


@pytest.fixture
def desktop(open_app):
    app = open_app(path="#/computers")
    app.link("Remove: Desktop").click()
    app.title("What happened to Desktop?")
    return app


def to_the_last_step(app, why, when=None):
    app.tick(why)
    app.click("Next")
    app.title(PASSWORD)
    app.click(CHANGED)
    if why == LOST:
        app.title(WHEN)
        if when is None:
            app.tick("I don’t know, or nobody could have used it")
        else:
            app.tick("I know the day")
            app.field("First day without it").fill(when)
        app.click("Next")


# ---- removing one ----


def test_an_old_computer(desktop):
    app = desktop
    app.has_focus("What happened to Desktop?")
    app.click("Next")
    app.sees("Choose an answer.")
    app.tick(OLD)
    app.click("Next")
    app.title("Remove Desktop?")
    app.sees("Desktop gets nothing new any more, and nothing new is taken from it.", "What is already on it stays there.")
    app.misses("Do you have your recovery kit here?", "It had removed", "It has added", "The recovery kit that works now")
    assert app.program.called("computers.remove") == []
    app.click("Remove it")
    app.news("Desktop is removed.")
    app.title("Computers and recovery")
    assert app.asked("computers.remove") == {"id": "computer-2"}
    expect(app.page.locator(".computer")).to_have_count(1)


def test_a_stolen_computer(desktop):
    app = desktop
    text, start = day(1)
    to_the_last_step(app, LOST, text)
    app.title("Remove Desktop?")
    app.sees("What it did on", "or later does not count.")
    assert app.asked("computers.look") == {"id": "computer-2", "since": start}

    # The kit is asked for, but nobody has to have it with them.
    app.click("Remove it")
    app.sees("This is still empty.")
    app.field("Recovery key").fill(app.program.new_key())
    app.expects("computers.remove")
    app.click("Remove it")
    app.sees("This recovery kit does not fit your brain.")
    key = app.program.key
    app.field("Recovery key").fill(key)
    app.click("Remove it")
    app.title("Desktop is removed.")
    app.has_focus("Desktop is removed.")
    assert app.program.called("computers.remove")[-1] == {"id": "computer-2", "since": start, "key": key}
    app.is_nowhere(key)
    app.sees("Your recovery kit.", "Your other passwords.", "Your other computers.", "Look at the first page and at the chats.")
    app.click("Done")
    app.title("Computers and recovery")


def test_without_the_kit_and_without_a_day(desktop):
    app = desktop
    to_the_last_step(app, LOST)
    app.sees("What it saved until now stays.")
    app.tick("No, go on without it")
    app.sees("somebody who is quick could remove this one with it")
    expect(app.field("Recovery key")).to_have_count(0)
    app.click("Remove it")
    app.title("Desktop is removed.")
    assert app.asked("computers.remove") == {"id": "computer-2"}


def test_who_has_no_kit_is_not_asked_for_it(open_app):
    def prepare(app):
        app.program.kit_saved = False

    app = open_app(path="#/computers/computer-2", prepare=prepare)
    to_the_last_step(app, LOST)
    app.title("Remove Desktop?")
    app.misses("Do you have your recovery kit here?")
    app.click("Remove it")
    app.title("Desktop is removed.")


def test_a_day_that_can_not_be_right(desktop):
    app = desktop
    app.tick(LOST)
    app.click("Next")
    app.click(CHANGED)
    app.click("Next")
    app.sees("Choose an answer.")
    app.tick("I know the day")
    app.misses("Choose an answer.")
    field = app.field("First day without it")
    # Nothing, tomorrow, and before the computer was added.
    for text in ("", day(-1)[0], day(61)[0]):
        field.fill(text)
        app.click("Next")
        app.sees("Choose a day on which the computer was already in your brain, and not one in the future.")
        expect(field).to_be_focused()
        app.title(WHEN)
    field.fill(day(60)[0])
    app.click("Next")
    app.title("Remove Desktop?")


def test_going_back_keeps_the_answers(desktop):
    app = desktop
    text, _ = day(3)
    to_the_last_step(app, LOST, text)
    app.title("Remove Desktop?")
    app.click("Back")
    app.title(WHEN)
    expect(app.field("First day without it")).to_have_value(text)
    text, start = day(2)
    app.field("First day without it").fill(text)
    app.click("Next")
    app.title("Remove Desktop?")
    assert app.asked("computers.look", times=2)["since"] == start
    for title in (WHEN, PASSWORD, "What happened to Desktop?"):
        app.click("Back")
        app.title(title)
    expect(app.field(LOST)).to_be_checked()
    app.click("Cancel")
    app.title("Computers and recovery")
    assert app.program.called("computers.remove") == []


def test_an_unknown_computer(open_app):
    """Whoever let it in is perhaps not in the right hands either."""

    def prepare(app):
        quarrel(app.program)
        app.program.told = False

    app = open_app(path="#/computers", prepare=prepare)
    app.link("Remove: Phone").click()
    to_the_last_step(app, UNKNOWN)
    app.title("Remove Phone?")
    app.sees("nothing that it ever did counts.")
    assert app.asked("computers.look") == {"id": "computer-5", "since": 0}
    app.field("Recovery key").fill(app.program.key)
    app.click("Remove it")
    app.title("Phone is removed.")
    app.sees("Your other computers don’t know it yet.", "Tablet had added it.")
    app.link("Look at that computer").click()
    app.title("What happened to Tablet?")


def test_from_the_notice_about_a_new_computer(open_app):
    def prepare(app):
        app.program.notices = [{**NEW_COMPUTER, "id": "computer:computer-2"}]

    app = open_app(prepare=prepare)
    app.link("That was not me").click()
    app.title("What happened to Desktop?")


def test_only_on_this_computer(open_app):
    """Without a copy there is no password to change."""

    def prepare(app):
        app.program.place = None

    app = open_app(path="#/computers/computer-2", prepare=prepare)
    app.tick(LOST)
    app.click("Next")
    app.title(WHEN)


@pytest.mark.parametrize("who", ["computer-1", "nobody"])
def test_not_a_computer_that_can_be_removed(open_app, who):
    app = open_app(path=f"#/computers/{who}")
    app.title("This computer is not in your brain.")
    app.link("Computers").last.click()
    app.title("Computers and recovery")


def test_nobody_is_removed_in_secret(desktop):
    """The program refuses it as long as the other computers would not hear of it."""
    app = desktop
    app.expects("computers.remove")
    hint = "Nothing was changed, because your other computers would not hear of it. Try again later."
    app.program.errors["computers.remove"] = [Problem("offline", "OneDrive is away for a moment.", hint)]
    app.tick(OLD)
    app.click("Next")
    app.click("Remove it")
    expect(app.page.get_by_role("alert")).to_contain_text(hint)
    app.click("Remove it")
    app.news("Desktop is removed.")


def test_the_others_do_not_know_it_yet(desktop):
    app = desktop
    app.program.told = False
    app.tick(OLD)
    app.click("Next")
    app.click("Remove it")
    app.news("Desktop is removed here, but your other computers don’t know it yet. Mytopus goes on trying.")


# ---- it is out already ----


def test_somebody_else_had_it_before(open_app):
    """The person finds out later that the old laptop was not only old."""
    app = open_app(path="#/computers")
    app.fold("One removed computer").click()
    app.link("Somebody else could have had it: Old laptop").click()
    app.title("What happened to Old laptop?")
    app.sees("It is removed already.", "Laptop removed it on")
    expect(app.field(OLD)).to_have_count(0)
    text, start = day(95)
    to_the_last_step(app, LOST, text)
    app.title("Undo what Old laptop did?")
    app.misses("What is already on it stays there.")
    app.field("Recovery key").fill(app.program.key)
    app.click("Undo it")
    app.title("Old laptop is removed.")
    assert app.asked("computers.remove")["since"] == start


def test_it_was_only_out_and_stays_so(open_app):
    app = open_app(path="#/computers/computer-3")
    to_the_last_step(app, LOST)
    app.title("Old laptop stays removed")
    app.misses("Do you have your recovery kit here?")
    app.click("Next")
    app.title("Old laptop is removed.")
    assert app.program.called("computers.remove") == []


def test_too_late_for_this_brain(open_app):
    """Then only a new brain helps, and the way to it is right there."""

    def prepare(app):
        app.program.signs = None

    app = open_app(path="#/computers/computer-3", prepare=prepare)
    to_the_last_step(app, UNKNOWN)
    app.sees("This can’t be undone any more in this brain.")
    expect(app.button("Undo it")).to_have_count(0)
    app.click(RENEW)
    app.title(RENEW)
    app.click("Back")
    app.title("What happened to Old laptop?")


# ---- somebody else has shut out this computer ----


def shut_out(phase="removed", **more):
    def prepare(app):
        program = app.program
        program.phase = phase
        me = program.this()
        by = {"id": "computer-2", "name": "Desktop", "at": program.ago(2 * HOUR)}
        me.update(removed=True, removed_by=by, contested=phase == "contested")
        program.deeds["computer-2"] = {"removed": [{"id": me["id"], "name": me["name"], "at": by["at"]}], "changes": 4}
        for name, value in more.items():
            setattr(program, name, value)

    return prepare


@pytest.mark.parametrize(("phase", "way"), [("removed", "That was not me"), ("contested", "Decide here")])
def test_a_thief_has_shut_out_this_computer(open_app, phase, way):
    app = open_app(prepare=shut_out(phase))
    app.click(way)
    app.title(BACK_IN)
    app.has_focus(BACK_IN)
    app.sees("You need your recovery kit for this.", PASSWORD)
    app.click(CHANGED)
    app.title("Who should be out?")
    app.sees("It removed this computer on")
    app.click("Remove: Desktop")
    app.title("What happened to Desktop?")
    expect(app.field(OLD)).to_have_count(0)
    app.tick(LOST)
    app.click("Next")
    app.title(WHEN)  # the password was the first thing here
    app.tick("I don’t know, or nobody could have used it")
    app.click("Next")
    app.title("Remove Desktop?")
    app.sees("This computer belongs to your brain again.", "That is 4 changes.")
    app.misses("Do you still have that one?")
    # Without the kit, anybody who has this computer could decide.
    app.sees("This decision needs it.")
    expect(app.field("No, go on without it")).to_have_count(0)
    app.field("Recovery key").fill(app.program.key)
    app.click("Remove it")
    app.title("Desktop is removed.")
    assert app.asked("computers.remove") == {"id": "computer-2", "back": ["computer-1"], "key": app.program.key}
    # The page stays, although the brain can be used again.
    app.look()
    app.title("Desktop is removed.")
    app.click("Done")
    app.title(re.compile("things? waits? for your OK|Everything is fine"))


def test_two_have_shut_out_this_computer(open_app):
    def prepare(app):
        shut_out()(app)
        quarrel(app.program)
        app.program.removed_by = [{"id": one, "name": name, "at": app.program.ago(HOUR)} for one, name in (("computer-2", "Desktop"), ("computer-4", "Tablet"))]
        for one in ("computer-2", "computer-4"):
            app.program.deeds[one] = {"removed": [{"id": "computer-1", "name": "Laptop", "at": app.program.ago(HOUR)}]}

    app = open_app(prepare=prepare)
    app.click("That was not me")
    app.click(CHANGED)
    for name in ("Desktop", "Tablet"):
        app.click(f"Remove: {name}")
        app.tick(UNKNOWN)
        app.click("Next")
        app.sees("This computer stays shut out for now" if name == "Desktop" else "This computer belongs to your brain again.")
        app.field("Recovery key").fill(app.program.key)
        app.click("Remove it")
        app.title(f"{name} is removed.")
        app.click("Done")
        if name == "Desktop":
            app.title("This computer is still shut out")
            expect(app.button("Remove: Desktop")).to_have_count(0)
    app.title(re.compile("things? waits? for your OK|Everything is fine"))


def test_a_thief_with_the_recovery_kit(open_app):
    """What a kit has said can't be taken back. What helps is another computer or a new brain."""
    kit = [{"id": "kit-1", "name": None, "at": 1_790_000_000_000}]
    app = open_app(prepare=shut_out(removed_by=kit))
    app.click("That was not me")
    app.click(CHANGED)
    app.sees("It was not another computer that removed this one.", "It was removed with a recovery kit on", "Then somebody else may have your recovery kit.")
    app.click(RENEW)
    app.title(RENEW)
    app.click("Back")
    app.title(REMOVED)


def test_nothing_has_changed_on_the_way_back(open_app):
    app = open_app(prepare=shut_out())
    app.click("That was not me")
    app.click(CHANGED)
    app.click("Remove: Desktop")
    for title in ("What happened to Desktop?", "Who should be out?", BACK_IN):
        app.title(title)
        app.click("Back")
    app.title(REMOVED)
    app.has_focus(REMOVED)
    assert app.program.called("computers.remove") == []


# ---- a new brain ----


def unfold_the_worst(app):
    # The list of computers is above it. If it came at the same moment, the click would miss.
    app.settle()
    app.fold("Somebody else had a computer and my recovery kit").click()


def test_a_new_brain(open_app):
    app = open_app(path="#/computers")
    unfold_the_worst(app)
    app.click(RENEW)
    app.title(RENEW)
    app.sees("Your old one does not open the new brain.")
    app.click("Next")
    app.title("Did somebody else have one of these computers?")
    app.tick("Desktop")
    # Nothing is taken for an answer that is none.
    app.click("Start the new brain")
    app.sees("Choose an answer.")
    app.tick("I know the day")
    field = app.field("First day without it")
    for impossible in ("", day(-1)[0]):
        field.fill(impossible)
        app.click("Start the new brain")
        app.sees("Choose a day on which the computer was already in your brain, and not one in the future.")
    field.fill(day(-1)[0])
    app.click("Start the new brain")
    app.sees("Choose a day on which the computer was already in your brain, and not one in the future.")
    expect(field).to_be_focused()
    text, start = day(2)
    field.fill(text)
    old = app.program.key
    app.click("Start the new brain")
    app.title("Your recovery kit")
    assert app.asked("setup.create") == {"computer_name": "Laptop", "take_over": True, "without": {"computer-2": start}}
    assert app.program.key != old

    # The kit is only of use when it is saved, so this goes on although the brain is ready.
    app.look()
    app.title("Your recovery kit")
    app.click("I have saved it")
    app.field("Type the last 6 letters").fill(app.program.key[-6:])
    app.click("Check")
    app.title("Your new brain is ready")
    app.sees("It has to be an empty folder, not the old one.")
    app.click("Choose a place for a copy")
    app.title("Settings")


def test_a_day_that_nobody_knows(open_app):
    app = open_app(path="#/computers")
    unfold_the_worst(app)
    app.click(RENEW)
    app.click("Next")
    app.tick("Desktop")
    app.tick("I don’t know, or nobody could have used it")
    app.click("Start the new brain")
    app.title("Your recovery kit")
    assert app.asked("setup.create") == {"computer_name": "Laptop", "take_over": True}


def test_a_foreign_computer_brings_nothing_along(open_app):
    """A thief can have added it, and with a wrong clock no day would be possible."""
    app = open_app(path="#/computers", prepare=lambda app: app.program.need_computer("computer-2").update(added=app.program.ago(-900 * HOUR)))
    unfold_the_worst(app)
    app.click(RENEW)
    app.click("Next")
    app.tick("Desktop")
    app.tick(UNKNOWN)
    app.click("Start the new brain")
    app.title("Your recovery kit")
    assert app.asked("setup.create") == {"computer_name": "Laptop", "take_over": True, "without": {"computer-2": 0}}


@pytest.mark.parametrize("phase", ["ready", "removed"])
def test_the_new_brain_goes_wrong(open_app, phase):
    """Everything is as before, and the person can try again or go back."""
    app = open_app(path="#/computers", prepare=shut_out() if phase == "removed" else None)
    app.expects("setup.create")
    app.program.errors["setup.create"] = [Problem("busy", "Another program is using the brain right now.", "Try again in a moment.")]
    if phase == "ready":
        unfold_the_worst(app)
    else:
        app.click("That was not me")
        app.click(CHANGED)
    app.click(RENEW)
    app.click("Next")
    app.click("Start the new brain")
    app.sees("Another program is using the brain right now.")
    app.click("Back")
    app.title(RENEW)
    app.click("Back")
    app.title("Computers and recovery" if phase == "ready" else REMOVED)


def test_it_takes_a_while(open_app):
    app = open_app(path="#/computers")
    unfold_the_worst(app)
    app.click(RENEW)
    app.click("Next")
    held = app.hold("setup.create")
    app.click("Start the new brain")
    held.wait_for(1)
    app.sees("Please leave Mytopus open.")
    expect(app.button("Back")).to_have_count(0)
    app.click("Start the new brain")
    app.settle()
    assert len(held.requests) == 1


MOVE = "Move to the new brain"


def test_another_computer_moves_to_the_new_brain(open_app):
    app = open_app(path="#/computers")
    unfold_the_worst(app)
    app.click(MOVE)
    app.title(MOVE)
    app.has_focus(MOVE)
    app.sees("choose the new one and not the old one")
    app.click("Back")
    app.title("Computers and recovery")
    unfold_the_worst(app)
    app.click(MOVE)
    app.look()
    app.settle()
    app.title(MOVE)  # it does not end because the brain works
    app.click("Next")
    app.click("Next")
    app.title("Where is your copy?")
    app.click("Next")
    app.field("Code from the other computer").fill(CODE)
    app.click("Next")
    app.click("Yes, the same number")
    app.title("Which agents should share the memory?")
    assert app.asked("setup.join_start")["put_aside"] is True


# ---- this computer exists twice, or can't read what is new ----


@pytest.mark.parametrize(("about", "again"), [("twice:Laptop", True), ("no-key", True), ("no-key", False), ("full", True)])
def test_set_up_a_computer_again_that_works(open_app, about, again):
    def prepare(app):
        app.program.again = again
        app.program.notices = [{"id": about, "level": "warn", "message": "Something is odd here.", "hint": None, "can_close": False}]

    app = open_app(prepare=prepare)
    app.sees("Something is odd here.")
    if not again or about == "full":
        expect(app.button("Set up this computer again")).to_have_count(0)
        return
    app.click("Set up this computer again")
    app.title("Set up this computer again")
    app.look()
    app.settle()
    app.title("Set up this computer again")  # it does not end because the brain works
    assert [text.split("\n")[0] for text in app.page.locator(".way").all_inner_texts()] == ["Use my recovery kit", "Add this computer", RENEW]
    app.button("Use my recovery kit", exact=False).click()
    app.click("Next")
    app.click("Next")
    app.field("Recovery key").fill(app.program.key)
    app.click("Next")
    app.title("Which of these computers do you still have?")
    assert app.asked("setup.recover_open")["put_aside"] is True
