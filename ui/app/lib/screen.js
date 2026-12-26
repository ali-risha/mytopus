// What all screens of the finished app have in common.

import { call } from '../bridge.js';
import { h, Part } from './dom.js';
import { watch } from './live.js';
import { justArrived } from './router.js';
import { t } from './text.js';
import { Answer, drawing, icon } from './ui.js';

/** A screen that loads data, and loads it again when something changed on this or another computer. */
export class Screen extends Part {
  answers = [];

  /** Data that this screen shows. Loaded when it opens and after every change. */
  ask(get) {
    const answer = new Answer(this, get);
    this.answers.push(answer);
    return answer;
  }

  opened() {
    this.unwatch = watch((isNew) => {
      if (isNew) this.refresh();
    });
    this.refresh();
  }

  closed() {
    this.unwatch();
  }

  refresh() {
    return Promise.all(this.answers.map((answer) => answer.load()));
  }
}

/**
 * Load the first pages of a long list. All of them again each time, so that the list stays as long as it was and nothing
 * is there twice. `name` is the field of the answer that has the list.
 */
export async function loadPages(method, name, question, pages, size) {
  const all = [];
  let answer = null;
  for (let page = 0; page < pages; page += 1) {
    answer = await call(method, { ...question, offset: all.length, limit: size });
    all.push(...answer[name]);
    if (answer[name].length === 0 || all.length >= answer.total) break;
  }
  return { ...answer, [name]: all };
}

/** The title of a screen, one main button beside it, and a sentence below. */
export function head(title, { action, intro, focus = true } = {}) {
  return h(
    'header',
    { class: 'head' },
    h('div', { class: 'head-row' }, h('h1', { tabindex: -1, id: 'page-title', focus: focus && justArrived() }, title), action),
    intro && h('p', { class: 'intro', id: 'page-intro' }, intro),
  );
}

/** Instead of a page, when the thing that it is about does not exist any more. */
export const gone = (text) => h('div', { class: 'nothing' }, drawing('empty'), h('h1', { tabindex: -1, focus: justArrived() }, text));

/**
 * The properties of a screen that has a list with a reading pane beside it. In a narrow window only one of them can be
 * seen: the list, or what is open. `open` is the id of what the person opened, or null.
 */
export const splitScreen = (open) => ({ class: 'screen has-split', 'data-open': open === null ? null : 'yes' });

/** The list and the pane. `back` is the address of the list. */
export function split({ list, detail, open, back }) {
  return h(
    'div',
    { class: 'split' },
    h('div', { class: 'split-list' }, list),
    h(
      'div',
      // Made anew for each thing, so that every one is read from its top.
      { class: 'split-detail', key: open ?? '' },
      open !== null && h('a', { class: 'back', href: back }, icon('back', 'flip'), h('span', null, t('back.list'))),
      detail,
    ),
  );
}

/** The link from one thing back to the list it is in, on its own page. */
export const backLink = (href, label) => h('a', { class: 'back always', href }, icon('back', 'flip'), h('span', null, label));
