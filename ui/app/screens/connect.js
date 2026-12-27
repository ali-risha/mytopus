// Connecting an agent: what it gets, what that changes in its files, and what it already knows.
// Used in the set-up and on the page of an agent.

import { call } from '../bridge.js';
import { h, Part } from '../lib/dom.js';
import { Changes } from '../lib/lines.js';
import { act } from '../lib/live.js';
import { t, visible } from '../lib/text.js';
import { theirs } from '../lib/theirs.js';
import { Answer, button, Field, Fold, note, Tick } from '../lib/ui.js';
import { fromWhere, kindTag } from '../lib/words.js';

const FIRST = 30;

const EVERYTHING = Object.freeze({ text: true, skills: true, tools: true, extras: true, start_note: true, unasked: true });
export const NOTHING = Object.freeze({ text: false, skills: false, tools: false, extras: false, start_note: false, unasked: false });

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
  ['unasked', 'gets.unasked', 'gets.unasked.hint'],
];

/** Grok Build in the terminal also reads what is in the settings of Claude Code. */
const hintFor = (agent, name, hint) => t(name === 'unasked' && agent.id === 'claude-code' ? 'gets.unasked.hint.claude' : hint);

/**
 * What an agent gets at first. A connection that is there already keeps what the person chose about asking, because only
 * they can allow that.
 */
export const firstOptions = (agent) =>
  Object.freeze({ ...EVERYTHING, unasked: agent.can_be_unasked && (agent.options === null || agent.options.unasked) });

/** The names of the options that have an effect for an agent. */
export const optionsFor = (agent) => Object.keys(EVERYTHING).filter((name) => name !== 'unasked' || agent.can_be_unasked);

/** One tick for each option in `some`. `choose` is called with the new options. */
export const optionTicks = (agent, options, choose, some = optionsFor(agent)) =>
  h(
    'fieldset',
    { class: 'choices' },
    h('legend', null, t('gets')),
    PARTS.filter(([name]) => some.includes(name)).map(([name, label, hint]) =>
      h(Tick, {
        key: name,
        label: t(label),
        hint: hintFor(agent, name, hint),
        checked: options[name],
        onchange: (event) => choose({ ...options, [name]: event.target.checked }),
      }),
    ),
  );

/** Only the tick for using Mytopus without asking. There can be one for each of many agents on a page. */
export const unaskedTick = (agent, options, choose) =>
  h(Tick, {
    label: t('gets.unasked'),
    hint: hintFor(agent, 'unasked', 'gets.unasked.hint'),
    'aria-label': t('for_one', { action: t('gets.unasked'), title: visible(agent.name) }),
    checked: options.unasked,
    onchange: (event) => choose({ ...options, unasked: event.target.checked }),
  });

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
/** Somebody else made it, so it may be nothing for all agents. */
const isAdded = ({ source }) => source?.kind === 'account' || source?.kind === 'plugin';

/** What an agent already knows, with ticks for what to bring in. `changed()` is called when `keys` may be different. */
export class Known extends Part {
  answer = new Answer(this, () => call('agents.look', { id: this.props.id }));
  /** What the person said themselves, by the key: whether it has a tick. */
  chosen = new Map();
  /** Whether the program knows what the person wants with everything that has a tick or none. */
  hasDecided = false;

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

  /** Whether the person could see what there is. */
  get isShown() {
    return this.answer.data !== undefined;
  }

  get fresh() {
    return (this.answer.data?.found ?? []).filter((one) => !one.known && one.problem === null);
  }

  /**
   * What looks odd or is from somebody else has no tick at first, because the person should look at it before. What they
   * did not want has none either.
   */
  isTicked(one) {
    return this.chosen.get(one.key) ?? !(isOdd(one) || isAdded(one) || one.left);
  }

  get ticked() {
    return this.fresh.filter((one) => this.isTicked(one));
  }

  /** What would be brought in. */
  get keys() {
    return this.ticked.map((one) => one.key);
  }

  /** What the person does not want. It never comes in by itself later. */
  get left() {
    return this.fresh.filter((one) => !this.isTicked(one)).map((one) => one.key);
  }

  /** Also without any tick. From then on, Mytopus keeps looking for what is new. */
  async bringIn(area) {
    const { keys, left } = this;
    const result = await act('agents.bring_in', { id: this.props.id, area, keys, left });
    this.hasDecided = true;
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
    // What the person left out before comes last in its group.
    const fresh = this.fresh.sort((a, b) => a.left - b.left);
    const odd = fresh.filter(isOdd);
    const usual = fresh.filter((one) => !isOdd(one) && !isAdded(one));
    const added = fresh.filter((one) => !isOdd(one) && isAdded(one));
    const stay = found.filter((one) => one.problem !== null);
    const known = found.length - fresh.length - stay.length;
    const show = (one) => this.tick(one);
    return [
      fresh.every((one) => one.left) && h('p', { class: 'quiet' }, t('known.none')),
      odd.length > 0 &&
        h('div', { class: 'odd' }, note('warn', t('known.odd', { n: odd.length }), t('known.odd.text', { n: odd.length })), h(Few, { all: odd, show })),
      usual.length > 1 && this.tickButton(usual),
      usual.length > 0 && h(Few, { all: usual, show }),
      added.length > 0 &&
        h(
          'div',
          { class: 'added' },
          h('h3', null, t('known.added')),
          h('p', null, t('known.added.text')),
          added.length > 1 && this.tickButton(added, t('known.added')),
          h(Few, { all: added, show }),
        ),
      stay.length > 0 &&
        h(Fold, {
          label: t('known.stay', { n: stay.length }),
          inside: () => h('ul', { class: 'reasons' }, stay.map((one) => h('li', { key: one.key }, h('strong', null, theirs(one.title)), ' ', theirs(one.problem)))),
        }),
      known > 0 && h('p', { class: 'hint' }, t('known.already', { n: known })),
    ];
  }

  /** `title` says for which group it is, if there is more than one. */
  tickButton(some, title = null) {
    const isAnyTicked = some.some((one) => this.isTicked(one));
    const action = t(isAnyTicked ? 'known.untick' : 'known.tick');
    return h('p', null, button(action, () => this.choose(some, !isAnyTicked), { kind: 'quiet', 'aria-label': title && t('for_one', { action, title }) }));
  }

  tick(one) {
    const { key, kind, title, preview, path, files, reasons, source, left } = one;
    const about = [fromWhere(source), left && t('known.left_before'), ...reasons.map((reason) => theirs(reason))].filter(Boolean);
    return h(Tick, {
      key,
      label: theirs(title || fileName(path)),
      hint: about.length > 0 && about.map((line, index) => [index > 0 && h('br'), line]),
      checked: this.isTicked(one),
      more: h(
        'div',
        null,
        preview && preview !== title && theirs(preview, 'p', { class: 'row-preview' }),
        h('p', { class: 'meta' }, kindTag(kind), theirs(path, 'span', { class: 'path' })),
        files.length > 0 && moreFiles(files),
      ),
      onchange: () => this.choose([one], !this.isTicked(one)),
    });
  }

  choose(some, isTicked) {
    for (const { key } of some) this.chosen.set(key, isTicked);
    this.hasDecided = false;
    this.update();
    this.props.changed();
  }
}

const isAnyFresh = (lists) => lists.some((list) => list.fresh.length > 0);

/** The words for the button that brings in what has a tick in these lists. */
export function bringInWords(lists) {
  const count = lists.reduce((sum, list) => sum + list.keys.length, 0);
  if (count > 0) return t('known.bring_in', { n: count });
  return t(isAnyFresh(lists) ? 'known.bring_in.nothing' : 'known.go_on');
}

/** Where everything goes that has a tick. What belongs to a project already has its area. */
export function whichArea({ lists, areas, area, choose }) {
  const ticked = lists.flatMap((list) => list.ticked);
  return (
    areas.length > 1 &&
    ticked.some((one) => one.area === null) &&
    h(Field, {
      label: t('known.area'),
      hint: ticked.some((one) => one.area !== null) && t('known.area.projects'),
      tag: 'select',
      value: area,
      options: areas.map(({ id, title }) => ({ value: id, label: visible(title) })),
      onchange: (event) => choose(event.target.value),
    })
  );
}

/**
 * What was brought in, what was left out and why, what waits for an OK, and how it goes on. `look(words, screen)` makes
 * the way to another screen.
 */
export const broughtIn = ({ saved, waiting, skipped }, look) => [
  note(
    'ok',
    saved === 0 ? t('known.done.nothing') : t('known.done', { n: saved }),
    skipped.length > 0 &&
      h(Fold, {
        label: t('known.left', { n: skipped.length }),
        inside: () => h('ul', { class: 'reasons' }, skipped.map(({ title, why }, index) => h('li', { key: index }, h('strong', null, theirs(title)), ' ', theirs(why)))),
      }),
  ),
  waiting > 0 && note('warn', t('known.waits', { n: waiting }), t('known.waits.text', { n: waiting }), look(t('known.waits.look', { n: waiting }), 'waiting')),
  note('info', t('known.from_now'), t('known.from_now.text'), look(t('known.from_now.open'), 'settings')),
];
