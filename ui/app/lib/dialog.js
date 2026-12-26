// Dialogs. The browser's own <dialog> keeps the focus inside, makes the rest of the page silent for screen readers,
// and gives the focus back to where it was.

import { focusOn, h, mount, Part } from './dom.js';
import { t } from './text.js';
import { button, decide, iconButton, newId, trouble } from './ui.js';

class Frame extends Part {
  id = newId();

  opened() {
    this.node.showModal();
    focusOn(this.node.querySelector('[data-first]') ?? this.node.querySelector('h2'));
  }

  view({ title, inside, close, wide }) {
    // Content that has something to lose can ask before it is closed.
    const leave = () => (this.guard ? this.guard() : close(null));
    return h(
      'dialog',
      {
        class: `dialog ${wide ? 'wide' : ''}`,
        'aria-labelledby': this.id,
        ref: (node) => {
          this.node = node;
        },
        onkeydown: (event) => {
          if (event.key !== 'Escape' || event.defaultPrevented) return;
          event.preventDefault();
          event.stopPropagation();
          leave();
        },
        oncancel: (event) => {
          event.preventDefault();
          leave();
        },
      },
      h(
        'header',
        { class: 'dialog-head' },
        h('h2', { id: this.id, tabindex: -1 }, title),
        iconButton('close', t('close'), leave),
      ),
      inside({
        close,
        guard: (question) => {
          this.guard = question;
        },
      }),
    );
  }
}

const open = new Set();

/** The page behind a dialog looks a little different, see parts.css. */
const markPage = () => document.getElementById('app').toggleAttribute('data-behind', open.size > 0);

/**
 * Open a dialog. `inside({ close, guard })` describes its content. The promise has the value given to close(), or null
 * if the person closed it.
 */
export function openDialog({ title, inside, wide = false }) {
  return new Promise((resolve) => {
    const root = document.getElementById('dialogs');
    let takeAway = () => {};
    const close = (value = null) => {
      if (!open.delete(close)) return;
      markPage();
      node.close();
      takeAway();
      // The button that opened the dialog can be gone, for example because its row was deleted.
      if (document.activeElement === document.body) focusOn(document.querySelector('main h1'));
      resolve(value);
    };
    open.add(close);
    markPage();
    takeAway = mount(root, h(Frame, { title, wide, close, inside }));
    const node = root.lastElementChild;
  });
}

/** For example when the window shows something completely different now. */
export function closeAllDialogs() {
  for (const close of [...open]) close(null);
}

class Question extends Part {
  view({ text, more, yes, no, danger, act, close }) {
    return h(
      'div',
      { class: 'dialog-body' },
      text.map((line) => h('p', null, line)),
      more,
      this.error && trouble(this.error),
      h(
        'div',
        { class: 'dialog-foot' },
        decide(yes, () => this.go(act, close), { kind: danger ? 'danger' : 'main' }),
        decide(no ?? t('cancel'), () => close(null), { 'data-first': danger ? '' : null }),
      ),
    );
  }

  async go(act, close) {
    try {
      const value = act ? await act() : true;
      close(value ?? true);
    } catch (error) {
      this.error = error;
      this.update();
    }
  }
}

/**
 * Ask before something happens. `act` does it while the dialog is still open, so that an error can be shown there.
 * The answer is what `act` returned (or true), and null for no.
 */
export function askFirst({ title, text, more, yes, no, danger = false, act }) {
  return openDialog({ title, inside: ({ close }) => h(Question, { text, more, yes, no, danger, act, close }) });
}

/** Shows something and a button to close it. */
export function tellFirst({ title, inside, wide }) {
  return openDialog({
    title,
    wide,
    inside: ({ close }) =>
      h('div', { class: 'dialog-body' }, inside, h('div', { class: 'dialog-foot' }, button(t('close'), () => close(null), { kind: 'main' }))),
  });
}
