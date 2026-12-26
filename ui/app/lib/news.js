// Short news about what just happened, at the edge of the window, with a button to undo it. A screen reader reads them out.

import { h, mount, Part } from './dom.js';
import { t } from './text.js';
import { button, icon, iconButton, wayOut, wordsFor } from './ui.js';

const STAYS = 7_000;
// With a button to undo it, or if something went wrong.
const STAYS_LONGER = 20_000;
const MOST = 3;

let list = null;

class News extends Part {
  entries = [];
  last = 0;

  opened() {
    list = this;
  }

  add(entry) {
    const id = ++this.last;
    this.entries = [...this.entries, { ...entry, id }].slice(-MOST);
    this.update();
    this.wait(id, entry.undo || entry.level !== 'ok' ? STAYS_LONGER : STAYS);
  }

  /** News disappear by themselves, but not while somebody is pointing at them or has the focus in them. */
  wait(id, time) {
    setTimeout(() => {
      if (!this.entries.some((entry) => entry.id === id)) return;
      if (this.node.matches(':hover, :focus-within')) this.wait(id, 2_000);
      else this.remove(id);
    }, time);
  }

  remove(id) {
    this.entries = this.entries.filter((entry) => entry.id !== id);
    this.update();
  }

  async undo(entry) {
    entry.isBusy = true;
    try {
      await entry.undo();
    } finally {
      entry.isBusy = false;
    }
    this.remove(entry.id);
    this.add({ text: t('undone'), level: 'ok' });
  }

  view() {
    return h(
      'ul',
      {
        role: 'list',
        ref: (node) => {
          this.node = node;
        },
      },
      this.entries.map((entry) =>
        h(
          'li',
          { class: `news ${entry.level}`, key: entry.id },
          icon(entry.level),
          h('p', null, entry.text, entry.hint && [' ', entry.hint]),
          entry.link,
          entry.undo && button(t('undo'), () => this.undo(entry), { sign: 'undo', kind: 'quiet' }),
          iconButton('close', t('close'), () => this.remove(entry.id)),
        ),
      ),
    );
  }
}

/** Say what happened. `undo` is a function that takes it back, `link` leads to a screen. */
export function tell(text, { undo, level = 'ok', hint, link } = {}) {
  list?.add({ text, undo, level, hint, link });
}

/** Take back everything that was said. */
export function clearNews() {
  if (!list?.entries.length) return;
  list.entries = [];
  list.update();
}

/** Say that an action did not work. */
export function tellProblem(error) {
  // Then the whole window says so.
  if (error?.code === 'over') return;
  if (!error?.code) console.error(error);
  const { message, hint } = wordsFor(error);
  tell(message, { level: 'problem', hint, link: wayOut(error) });
}

/** Undo the newest thing that can be undone. For Ctrl+Z. True if there was one. */
export function undoNewest() {
  const entry = list?.entries.findLast((one) => one.undo && !one.isBusy);
  if (!entry) return false;
  list.undo(entry).catch(tellProblem);
  return true;
}

export function startNews(root) {
  mount(root, h(News));
}
