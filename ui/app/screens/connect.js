// Connecting an agent: what it gets, what that changes in its files, and what it already knows.
// Used in the set-up and on the page of an agent.

import { call } from '../bridge.js';
import { h, Part } from '../lib/dom.js';
import { Changes } from '../lib/lines.js';
import { act } from '../lib/live.js';
import { t } from '../lib/text.js';
import { theirs } from '../lib/theirs.js';
import { Answer, button, Fold, note, Tick } from '../lib/ui.js';
import { kindTag } from '../lib/words.js';

const FIRST = 30;

export const EVERYTHING = Object.freeze({ text: true, skills: true, tools: true, extras: true, start_note: true });

/**
 * This one is not a program but a folder that many agents read. It can be connected before the folder is there, and only
 * the person knows whether that is of any use.
 */
export const GENERAL = 'general';

const PARTS = [
  ['text', 'gets.text', 'gets.text.hint'],
  ['skills', 'gets.skills', 'gets.skills.hint'],
  ['tools', 'gets.tools', 'gets.tools.hint'],
  ['extras', 'gets.extras', 'gets.extras.hint'],
  ['start_note', 'gets.start_note', 'gets.start_note.hint'],
];

/** Ticks for what an agent gets. `choose` is called with the new options. */
export const optionTicks = (options, choose) =>
  h(
    'fieldset',
    { class: 'choices' },
    h('legend', null, t('gets')),
    PARTS.map(([name, label, hint]) =>
      h(Tick, {
        key: name,
        label: t(label),
        hint: t(hint),
        checked: options[name],
        onchange: (event) => choose({ ...options, [name]: event.target.checked }),
      }),
    ),
  );

const WHAT = new Map([
  ['new', 'file.new'],
  ['changed', 'file.changed'],
  ['removed', 'file.removed'],
]);

const fileName = (path) => path.split(/[\\/]/).findLast(Boolean) ?? path;

/** What the program says about an agent: what to do after connecting, what it can't do, and what was left out. */
export const goodToKnow = (title, texts) =>
  texts.length > 0 && note('info', title, [...new Set(texts)].map((text, index) => [index > 0 && h('br'), theirs(text)]));

function changeList({ changes, notes }, said) {
  return [
    goodToKnow(t('agent.notes'), notes.filter((text) => !said.includes(text))),
    changes.length === 0
      ? h('p', { class: 'quiet' }, t('plan.none'))
      : h(
          'ul',
          { class: 'plan', role: 'list' },
          changes.map(({ path, why, what, diff }, index) =>
            h(
              'li',
              { key: index },
              h(Fold, {
                label: [theirs(fileName(path)), ' ', h('span', { class: 'flag calm' }, t(WHAT.get(what)))],
                inside: () => h(Changes, { diff, mono: true }),
              }),
              theirs(why, 'p'),
              theirs(path, 'p', { class: 'path' }),
            ),
          ),
        ),
  ];
}

/**
 * What would change in the files of one agent, and doing exactly that. If a file or a choice is different by now,
 * nothing is written.
 */
export class Plan {
  /** With `options`, the agent is connected. Without, everything is taken away from its files again. */
  constructor(part, id, options = null) {
    this.id = id;
    this.options = options;
    this.answer = new Answer(part, async () => {
      const { options: wanted } = this;
      return { ...(await call('agents.preview', wanted ? { id, options: wanted } : { id, remove: true })), wanted };
    });
  }

  load() {
    return this.answer.load();
  }

  choose(options) {
    this.options = options;
    return this.load();
  }

  /** Whether the page shows what would happen now. */
  get isReady() {
    const { data, error } = this.answer;
    return data !== undefined && !error && data.wanted === this.options;
  }

  get count() {
    return this.answer.data?.changes.length ?? 0;
  }

  /** Do what was shown. The answer has notes for the person. */
  async carryOut() {
    const { id } = this;
    const { wanted, stamp } = this.answer.data;
    try {
      return await (wanted ? act('agents.connect', { id, options: wanted, stamp }) : act('agents.disconnect', { id, stamp }));
    } catch (error) {
      // The files are different now. Show what would happen now, and let the person decide again.
      if (error.code === 'changed') await this.load();
      throw error;
    }
  }

  /** `said` are the notes that the page shows already. */
  view(said = []) {
    return this.answer.show((data) => changeList(data, said));
  }
}

/** A long list begins with some of its entries. */
class Few extends Part {
  shown = FIRST;

  view({ all, show }) {
    const rest = all.length - this.shown;
    return h(
      'div',
      { class: 'few' },
      h('div', { class: 'choices' }, all.slice(0, this.shown).map(show)),
      rest > 0 &&
        button(t('list.more', { n: rest }), () => {
          this.shown = all.length;
          this.update();
        }),
    );
  }
}

/** The other files that belong to something. A few are shown at once, because there can be programs among them. */
function moreFiles(files) {
  const label = t('known.files', { n: files.length });
  const list = () => h('ul', { class: 'paths' }, files.map((path) => h('li', { key: path }, theirs(path, 'span', { class: 'path' }))));
  return files.length > 5 ? h(Fold, { label, inside: list }) : [h('p', { class: 'hint' }, label), list()];
}

const isOdd = (one) => one.reasons.length > 0;

/** What an agent already knows, with ticks for what to bring in. `changed()` is called when `keys` may be different. */
export class Known extends Part {
  answer = new Answer(this, () => call('agents.look', { id: this.props.id }));
  /** Where the person wants something else than what was ticked at first. */
  turned = new Set();

  opened() {
    this.load();
  }

  async load() {
    await this.answer.load();
    this.props.changed();
  }

  get isLoaded() {
    return this.answer.data !== undefined || this.answer.error !== null;
  }

  get fresh() {
    return (this.answer.data?.found ?? []).filter((one) => !one.known && one.problem === null);
  }

  /** What looks odd has no tick at first, because the person should look at it before. */
  isTicked(one) {
    return isOdd(one) === this.turned.has(one.key);
  }

  /** What would be brought in. */
  get keys() {
    return this.fresh.filter((one) => this.isTicked(one)).map((one) => one.key);
  }

  async bringIn(area) {
    const result = await act('agents.bring_in', { id: this.props.id, area, keys: this.keys });
    await this.load();
    return result;
  }

  view({ name }) {
    return h(
      'section',
      { class: 'known' },
      name && h('h2', null, theirs(name)),
      this.answer.show(({ found }) => this.list(found)),
    );
  }

  list(found) {
    const { fresh } = this;
    const odd = fresh.filter(isOdd);
    const usual = fresh.filter((one) => !isOdd(one));
    const isAnyTicked = usual.some((one) => this.isTicked(one));
    const stay = found.filter((one) => one.problem !== null);
    const known = found.length - fresh.length - stay.length;
    const show = (one) => this.tick(one);
    return [
      fresh.length === 0 && h('p', { class: 'quiet' }, t('known.none')),
      odd.length > 0 &&
        h('div', { class: 'odd' }, note('warn', t('known.odd', { n: odd.length }), t('known.odd.text', { n: odd.length })), h(Few, { all: odd, show })),
      usual.length > 1 &&
        h('p', null, button(isAnyTicked ? t('known.untick') : t('known.tick'), () => this.tickAll(usual, !isAnyTicked), { kind: 'quiet' })),
      usual.length > 0 && h(Few, { all: usual, show }),
      stay.length > 0 &&
        h(Fold, {
          label: t('known.stay', { n: stay.length }),
          inside: () => h('ul', { class: 'reasons' }, stay.map((one) => h('li', { key: one.key }, h('strong', null, theirs(one.title)), ' ', theirs(one.problem)))),
        }),
      known > 0 && h('p', { class: 'hint' }, t('known.already', { n: known })),
    ];
  }

  tick(one) {
    const { key, kind, title, preview, path, files, reasons } = one;
    return h(Tick, {
      key,
      label: theirs(title || fileName(path)),
      hint: isOdd(one) ? reasons.map((reason, index) => [index > 0 && h('br'), theirs(reason)]) : null,
      checked: this.isTicked(one),
      more: h(
        'div',
        null,
        preview && preview !== title && theirs(preview, 'p', { class: 'row-preview' }),
        h('p', { class: 'meta' }, kindTag(kind), theirs(path, 'span', { class: 'path' })),
        files.length > 0 && moreFiles(files),
      ),
      onchange: () => this.turn([one]),
    });
  }

  turn(some) {
    for (const { key } of some) {
      if (!this.turned.delete(key)) this.turned.add(key);
    }
    this.update();
    this.props.changed();
  }

  tickAll(some, on) {
    this.turn(some.filter((one) => this.isTicked(one) !== on));
  }
}

/** What was brought in, what was left out and why, and what waits for an OK. `look` leads to that. */
export const broughtIn = ({ saved, waiting, skipped }, look) => [
  note(
    'ok',
    t('known.done', { n: saved }),
    skipped.length > 0 &&
      h(Fold, {
        label: t('known.left', { n: skipped.length }),
        inside: () => h('ul', { class: 'reasons' }, skipped.map(({ title, why }, index) => h('li', { key: index }, h('strong', null, theirs(title)), ' ', theirs(why)))),
      }),
  ),
  waiting > 0 && note('warn', t('known.waits', { n: waiting }), t('known.waits.text', { n: waiting }), look(t('known.waits.look', { n: waiting }))),
];
