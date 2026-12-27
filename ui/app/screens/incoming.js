// A part of the settings: what comes from the agents into the memory by itself, what waits for an OK first, and what stays
// where it is.

import { h, Part } from '../lib/dom.js';
import { tell } from '../lib/news.js';
import { linkTo } from '../lib/router.js';
import { t } from '../lib/text.js';
import { say } from '../lib/theirs.js';
import { button, newId, Tick } from '../lib/ui.js';

/** `usual` is what the program does as long as the person has chosen nothing. `runs` is for what can start programs. */
const KINDS = [
  { kind: 'facts', usual: 'auto', name: 'incoming.facts', text: 'incoming.facts.text' },
  { kind: 'rules', usual: 'ask', name: 'incoming.rules', text: 'incoming.rules.text' },
  { kind: 'skills', usual: 'ask', name: 'incoming.skills', text: 'incoming.skills.text', runs: 'incoming.skills.runs' },
  { kind: 'added_skills', usual: 'ask', name: 'incoming.added_skills', text: 'incoming.added_skills.text', runs: 'incoming.skills.runs' },
  { kind: 'commands', usual: 'ask', name: 'incoming.commands', text: 'incoming.commands.text' },
  { kind: 'tools', usual: 'ask', name: 'incoming.tools', text: 'incoming.tools.text', runs: 'incoming.tools.runs' },
  { kind: 'extras', usual: 'ask', name: 'incoming.extras', text: 'incoming.extras.text' },
  { kind: 'projects', usual: 'ask', name: 'incoming.projects', text: 'incoming.projects.text' },
];

const WAYS = [
  ['auto', 'incoming.auto'],
  ['ask', 'incoming.ask'],
  ['off', 'incoming.off'],
];

const EVERYTHING = Object.fromEntries(KINDS.map(({ kind }) => [kind, 'auto']));
const USUAL = Object.fromEntries(KINDS.map(({ kind, usual }) => [kind, usual]));

/** `choices` has the way of each kind. `choose()` gets the ones that change, and is done when they are saved. */
export class Incoming extends Part {
  id = newId();

  view({ choices }) {
    return h(
      'section',
      null,
      h('h2', null, t('incoming.title')),
      h('p', null, t('incoming.text')),
      h(
        'div',
        { class: 'actions' },
        button(t('incoming.all'), () => this.chooseMany(EVERYTHING, 'incoming.all.done'), { kind: 'quiet' }),
        button(t('incoming.usual'), () => this.chooseMany(USUAL, 'incoming.usual.done'), { kind: 'quiet' }),
      ),
      h('div', { class: 'incoming' }, KINDS.map((one) => this.row(one, choices[one.kind]))),
      h(
        'div',
        { class: 'incoming-notes hint' },
        h('p', null, t('incoming.odd')),
        h('p', null, say('incoming.undo', { home: h('a', { href: linkTo('home') }, t('nav.home')) })),
        h('p', null, say('incoming.gets', { agents: h('a', { href: linkTo('agents') }, t('nav.agents')) })),
      ),
    );
  }

  row({ kind, name, text, runs }, chosen) {
    const id = `${this.id}-${kind}`;
    return h(
      'div',
      { key: kind },
      h(
        'fieldset',
        { 'aria-describedby': id },
        h('legend', null, t(name)),
        h(
          'div',
          { class: 'incoming-row' },
          h(
            'div',
            null,
            h('p', { class: 'hint', id }, t(text)),
            // Said when the person chooses it. It is a hint and no question, because this is a good choice for many people.
            runs && h('div', { role: 'status' }, chosen === 'auto' && h('p', { class: 'hint' }, t(runs))),
          ),
          h(
            'div',
            { class: 'choices in-row' },
            WAYS.map(([way, label]) => h(Tick, { key: way, type: 'radio', name: id, label: t(label), checked: chosen === way, onchange: () => this.props.choose({ [kind]: way }) })),
          ),
        ),
      ),
    );
  }

  async chooseMany(choices, done) {
    await this.props.choose(choices);
    tell(t(done));
  }
}
