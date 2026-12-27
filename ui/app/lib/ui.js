// The parts that all screens are made of.

import { focusOn, h, Part } from './dom.js';
import { linkTo } from './router.js';
import { ago, fullTime, t } from './text.js';
import { theirs } from './theirs.js';

let lastId = 0;
export const newId = () => `x${++lastId}`;

/** The name of the app with its picture. */
export const brand = () => h('p', { class: 'brand' }, h('img', { src: 'icon-small.svg', alt: '' }), t('app.name'));

/** A small picture beside a text. It never says something that the text does not say. */
export const icon = (name, more = '') => h('span', { class: `icon i-${name} ${more}`, 'aria-hidden': 'true' });

/** The octopus and other drawings. They are decoration, so a screen reader skips them. */
export const drawing = (name, className = 'drawing') => h('img', { src: `art/${name}.svg`, alt: '', class: className });

/** `kind` is main (one per screen), plain, quiet (looks like a text) or danger. */
export function button(label, onclick, { kind = 'plain', sign, type = 'button', ...props } = {}) {
  return h('button', { ...props, type, class: `button ${kind}`, onclick }, sign && icon(sign), h('span', null, label));
}

const MOMENT = 600;

/** See decide(). */
class Decide extends Part {
  isReady = false;

  opened() {
    this.timer = setTimeout(() => {
      this.isReady = true;
      this.update();
    }, MOMENT);
  }

  closed() {
    clearTimeout(this.timer);
  }

  view({ label, onclick, ...props }) {
    const act = (event) => {
      if (this.isReady) return onclick?.(event);
      // Without this, a button that sends a form would still do that.
      event.preventDefault();
      return null;
    };
    return button(label, act, { ...props, 'aria-disabled': this.isReady ? null : 'true' });
  }
}

/**
 * A button that decides something, in a place where there was something else a moment ago. At first it does nothing,
 * because the click can be the second half of a double click on what was there before. But it can take the focus from
 * the start, or somebody who goes through the page with the keyboard would walk past it.
 */
export const decide = (label, onclick, props) => h(Decide, { ...props, key: label, label, onclick });

/** A button that only has a picture. `label` is read out, and shown when pointed at. */
export const iconButton = (sign, label, onclick) =>
  h('button', { type: 'button', class: 'button quiet only-icon', 'aria-label': label, title: label, onclick }, icon(sign));

/** A link to another screen that looks like a button. */
export function linkButton(text, href, { kind = 'plain', sign, label = null } = {}) {
  return h('a', { href, class: `button ${kind}`, 'aria-label': label }, sign && icon(sign), h('span', null, text));
}

/**
 * The title of a card that opens a page. The whole card can be clicked, but there is only one link in it. `tag` is h2 when
 * the cards come right after the title of the screen.
 */
export const cardLink = (name, href, tag = 'h3') => [h(tag, null, h('a', { class: 'row-title', href }, name)), icon('forward', 'card-sign flip')];

/** Connects a field with its hint and with what is wrong with it, for screen readers. `about` see Field. */
function describe(id, hint, wrong, about) {
  const by = [!wrong && about, hint && `${id}-hint`, wrong && `${id}-wrong`].filter(Boolean).join(' ');
  return { 'aria-describedby': by || null, 'aria-invalid': wrong ? 'true' : null };
}

const whatIsWrong = (id, wrong) => h('p', { class: 'wrong', id: `${id}-wrong` }, icon('problem'), h('span', null, wrong));

/**
 * A field with its label, a hint and what is wrong with it. `tag` is input, textarea or select; all other properties
 * go to it. `about` has the ids of the title and the explanation above a field that takes the focus at once. A screen
 * reader reads them with the field, otherwise nobody would hear them.
 */
export class Field extends Part {
  id = newId();

  view({ label, hint, wrong, about, tag = 'input', options, after, className = '', ...props }) {
    const control = h(
      tag,
      { ...props, id: this.id, ...describe(this.id, hint, wrong, about) },
      options?.map(({ value, label: name }) => h('option', { value, key: value }, name)),
    );
    return h(
      'div',
      { class: `field ${className}` },
      h('label', { for: this.id }, label),
      hint && h('p', { class: 'hint', id: `${this.id}-hint` }, hint),
      after ? h('div', { class: 'field-row' }, control, after) : control,
      wrong && whatIsWrong(this.id, wrong),
    );
  }
}

/** Go to the first field that is not right, so that nobody has to search for it. */
export const toFirstWrong = (node) => focusOn(node.querySelector('[aria-invalid="true"]'));

/** For `about` of a field: the title of the page or step, and the text below it. */
export const ABOUT_PAGE = 'page-title page-intro';

/**
 * The title of a step. It takes the focus when the step opens, so that a screen reader starts there. A step with only one
 * field does that itself, see startInField().
 */
export const stepHead = (title, text, focus = true) => [
  h('h1', { tabindex: -1, id: 'page-title', focus, key: 'title' }, title),
  text && h('p', { class: 'intro', id: 'page-intro', key: 'intro' }, text),
];

/** A page that takes the whole window, with a picture beside it. `steps` says how far the person is. */
export const wholePage = (art, content, steps = null) =>
  h(
    'div',
    { class: 'setup' },
    h('header', { class: 'setup-side' }, brand(), steps, drawing(art, 'setup-art'), h('div', { class: 'setup-sea', 'aria-hidden': 'true' })),
    h('main', { class: 'setup-main' }, content),
  );

/** The buttons at the end of a step. */
export const foot = (...buttons) => h('div', { class: 'step-foot' }, buttons);

/**
 * Begin a step that is little more than one field: in this field, so that the person can type at once. But a keyboard
 * on the screen would cover the explanation, and if the field is further down, the page would jump past it. Then the
 * step begins at its title.
 */
export function startInField(node) {
  const field = node.querySelector('input, textarea');
  const isInView = field.getBoundingClientRect().bottom <= window.innerHeight;
  if (isInView && !matchMedia('(pointer: coarse)').matches) {
    field.focus();
    field.select();
  } else {
    focusOn(node.querySelector('h1, h2'));
  }
}

/** A box to tick, or one of several to choose, with an explanation below. */
export class Tick extends Part {
  id = newId();

  view({ label, hint, wrong, type = 'checkbox', more, ...props }) {
    return h(
      'div',
      { class: 'tick' },
      h('input', { ...props, type, id: this.id, ...describe(this.id, hint, wrong) }),
      h(
        'div',
        { class: 'tick-text' },
        h('label', { for: this.id }, label),
        hint && h('p', { class: 'hint', id: `${this.id}-hint` }, hint),
        wrong && whatIsWrong(this.id, wrong),
        more,
      ),
    );
  }
}

/** Something that is folded away. What is inside is only made when it is opened. */
export class Fold extends Part {
  wasOpen = Boolean(this.props.startOpen);

  view({ label, inside, sign, startOpen, className = '' }) {
    return h(
      'details',
      { class: `fold ${className}`, open: startOpen, ontoggle: (event) => this.turn(event.target.open) },
      h('summary', null, icon('forward', 'fold-sign flip'), sign && icon(sign), h('span', null, label)),
      this.wasOpen && h('div', { class: 'fold-inside' }, inside()),
    );
  }

  turn(open) {
    if (!open || this.wasOpen) return;
    this.wasOpen = true;
    this.update();
    this.props.onopen?.();
  }
}

const LEVELS = new Map([
  ['info', 'level.info'],
  ['ok', 'level.ok'],
  ['warn', 'level.warn'],
  ['problem', 'level.problem'],
]);

/** A message in the page. `level` is info, ok, warn or problem. */
export function note(level, message, hint, actions) {
  return h(
    'div',
    { class: `note ${level}`, role: level === 'problem' ? 'alert' : null },
    icon(level),
    h(
      'div',
      { class: 'note-text' },
      h('p', { class: 'note-message' }, h('span', { class: 'sr' }, t(LEVELS.get(level)), ' '), message),
      hint && h('p', null, hint),
      actions && h('div', { class: 'actions' }, actions),
    ),
  );
}

/** What to tell the person about an error: { message, hint }, as children for h(). */
export function wordsFor(error) {
  if (error?.code === 'gone') return { message: t('error.gone'), hint: t('error.gone.hint') };
  if (error?.code === 'closed') return { message: t('error.closed'), hint: t('error.closed.hint') };
  if (error?.code === 'over') return { message: t('error.over'), hint: t('error.over.hint') };
  if (error?.code && error.message) return { message: theirs(error.message), hint: error.hint && theirs(error.hint) };
  return { message: t('error.unknown'), hint: t('error.unknown.hint') };
}

/** An error that belongs to one field, for its `wrong`. */
export const asWrong = ({ message, hint }) => [theirs(message), hint && [' ', theirs(hint)]];

/** Where the person can put a problem right, if there is a screen for that. */
export const wayOut = (error) => error?.code === 'no_copy' && linkButton(t('home.choose_place'), linkTo('settings'));

export function trouble(error, actions) {
  const { message, hint } = wordsFor(error);
  return note('problem', message, hint, wayOut(error) || actions);
}

/** The program's own problems come as { message, hint } too. */
export const programNote = (level, { message, hint }, actions) => note(level, theirs(message), hint && theirs(hint), actions);

/** Shown when there is nothing yet: says what to do. */
export function nothing(title, text, actions, art = 'empty') {
  return h(
    'div',
    { class: 'nothing' },
    drawing(art),
    h('h2', null, title),
    text && h('p', null, text),
    actions && h('div', { class: 'actions' }, actions),
  );
}

export const loading = (text = t('loading')) => h('p', { class: 'loading', role: 'status' }, h('span', { class: 'dots', 'aria-hidden': 'true' }), text);

const SLOW = 300;

/**
 * Data from the program for one part of the page. While it is loaded again, the old data stays on the screen. A late
 * answer to an older question is ignored, and who waited for it waits for the newest one instead.
 */
export class Answer {
  data = undefined;
  error = null;
  slow = false;
  turn = 0;
  newest = null;

  constructor(part, get) {
    this.part = part;
    this.get = get;
  }

  /** Resolved as soon as the page shows the newest data, or what went wrong. */
  load() {
    this.turn += 1;
    this.newest = this.ask(this.turn);
    return this.newest;
  }

  async ask(turn) {
    if (this.data === undefined) {
      setTimeout(() => {
        if (turn !== this.turn || this.data !== undefined || this.error) return;
        this.slow = true;
        this.part.update();
      }, SLOW);
    }
    try {
      const data = await this.get();
      if (turn !== this.turn) return this.newest;
      this.data = data;
      this.error = null;
    } catch (error) {
      if (turn !== this.turn) return this.newest;
      this.error = error;
    }
    this.slow = false;
    this.part.update();
    return null;
  }

  /** Forget everything, for a new question. */
  reset() {
    this.turn += 1;
    this.newest = null;
    this.data = undefined;
    this.error = null;
    this.slow = false;
  }

  /** The data as `view` shows it, or that it is loading, or what went wrong. */
  show(view) {
    const { error } = this;
    // What is not there any more does not come back when it is asked for again.
    const failed = error && trouble(error, error.code !== 'not_found' && button(t('again'), () => this.load()));
    if (this.data === undefined) return failed || (this.slow && loading());
    return [failed, view(this.data)];
  }
}

// ---- time ----

const clocks = new Set();
setInterval(() => {
  for (const one of clocks) one.update();
}, 30_000);

/** "3 minutes ago". Stays right while the page is open, and shows the full time when pointed at. */
class Ago extends Part {
  opened() {
    clocks.add(this);
  }

  closed() {
    clocks.delete(this);
  }

  view({ at }) {
    return h('time', { title: fullTime(at) }, ago(at));
  }
}

export const since = (at) => h(Ago, { at });
