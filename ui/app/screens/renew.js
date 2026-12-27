// A new brain that knows everything this computer knows. It helps when the old one can't be made safe again, for example
// because somebody else has a computer and the recovery kit.

import { call } from '../bridge.js';
import { h, Part } from '../lib/dom.js';
import { look } from '../lib/live.js';
import { t } from '../lib/text.js';
import { say, theirs } from '../lib/theirs.js';
import { Answer, button, Field, foot, loading, newId, stepHead, Tick, toFirstWrong, trouble, wholePage } from '../lib/ui.js';
import { shutOutBy, whenSeen } from './computers.js';
import { KitSteps } from './kit.js';
import { fromDay, isPossibleDay, lostBetween } from './remove.js';

// What the person can say about a computer that somebody else had.
const KNOWN = 'known';
const UNKNOWN = 'unknown';
const FOREIGN = 'foreign';
const ANSWERS = [
  [KNOWN, 'remove.when.known', 'renew.known.hint'],
  [UNKNOWN, 'remove.when.unknown', 'renew.unknown.hint'],
  [FOREIGN, 'remove.unknown', 'renew.foreign.hint'],
];

const list = (texts) => h('ul', { class: 'names' }, texts.map((text) => h('li', { key: text }, t(text))));

/** `leave()` goes back, as long as nothing was done. `done(screen)` opens a screen of the finished app. */
export class NewBrain extends Part {
  step = 'about';
  hasBegun = false;
  /** The computers that somebody else had, by their id: which answer fits, and the day. Null until the person chooses. */
  lost = new Map();
  /** What is wrong with these answers, by the id of the computer. */
  wrong = new Map();
  kit = null;
  problem = null;
  group = newId();
  isWorking = false;
  computers = new Answer(this, () => call('computers.list'));

  opened() {
    document.title = t('app.title', { screen: t('renew'), app: t('app.name') });
    this.computers.load();
  }

  goTo(step) {
    Object.assign(this, { step, problem: null });
    window.scrollTo(0, 0);
    this.update();
  }

  view() {
    const page = h(
      'div',
      {
        ref: (node) => {
          this.node = node;
        },
      },
      this.computers.show(({ computers }) => this.page(computers)),
    );
    return wholePage(this.step === 'place' ? 'hello' : 'asking', page);
  }

  page(computers) {
    const own = computers.find((one) => one.this);
    const others = computers.filter((one) => one !== own);
    switch (this.step) {
      case 'who':
        return this.who(own, others);
      case 'kit':
        return h('div', { key: 'kit' }, stepHead(t('kit.title')), h(KitSteps, { kit: this.kit, done: () => this.goTo('place') }));
      case 'place':
        return this.place();
      default:
        return this.about(own, others);
    }
  }

  about(own, others) {
    const { leave } = this.props;
    const hasOthers = others.length > 0;
    return h(
      'form',
      { key: 'about', class: 'stack', onsubmit: () => (hasOthers ? this.goTo('who') : this.make(own)) },
      stepHead(t('renew'), t('renew.text')),
      list(['renew.comes', 'renew.kit', 'renew.others', 'renew.copy', 'renew.old']),
      this.state(),
      foot(button(t(hasOthers ? 'next' : 'renew.go'), null, { kind: 'main', type: 'submit' }), !this.isWorking && button(t('back'), leave)),
    );
  }

  who(own, others) {
    return h(
      'form',
      { key: 'who', class: 'stack', novalidate: true, onsubmit: () => this.take(own, others) },
      stepHead(t('renew.who'), t('renew.who.text')),
      h('fieldset', { class: 'choices' }, h('legend', { class: 'sr' }, t('renew.who')), others.map((one) => this.question(one))),
      this.state(),
      foot(button(t('renew.go'), null, { kind: 'main', type: 'submit' }), !this.isWorking && button(t('back'), () => this.goTo('about'))),
    );
  }

  question(computer) {
    const { id, name, removed_by: by } = computer;
    const answer = this.lost.get(id);
    return h(Tick, {
      key: id,
      label: theirs(name),
      checked: Boolean(answer),
      disabled: this.isWorking,
      onchange: () => {
        if (answer) this.lost.delete(id);
        else this.lost.set(id, { what: null, day: '' });
        this.wrong.delete(id);
        this.update();
      },
      more: h(
        'div',
        { class: 'stack' },
        by ? h('p', { class: 'meta' }, h('span', null, shutOutBy(by))) : whenSeen(computer),
        answer && this.since(computer, answer),
      ),
    });
  }

  since(computer, answer) {
    const { id, name } = computer;
    const wrong = this.wrong.get(id);
    const day = h(Field, {
      ...lostBetween(computer),
      label: t('remove.when.day'),
      value: answer.day,
      disabled: this.isWorking,
      wrong,
      oninput: (event) => {
        answer.day = event.target.value;
      },
    });
    return h(
      'fieldset',
      { class: 'choices' },
      h('legend', null, say('renew.since', { name })),
      ANSWERS.map(([what, label, hint], index) =>
        h(Tick, {
          key: what,
          type: 'radio',
          name: `${this.group}-${id}`,
          label: t(label),
          hint: t(hint),
          checked: answer.what === what,
          disabled: this.isWorking,
          wrong: answer.what === null && index === 0 && wrong,
          onchange: () => {
            answer.what = what;
            this.wrong.delete(id);
            this.update();
          },
          more: what === KNOWN && answer.what === KNOWN && day,
        }),
      ),
    );
  }

  state() {
    if (this.isWorking) return loading(t('renew.working'));
    return this.problem && trouble(this.problem);
  }

  take(own, others) {
    const wrongWith = (one) => {
      const answer = this.lost.get(one.id);
      if (answer?.what === null) return t('recover.open');
      return answer?.what === KNOWN && !isPossibleDay(one, answer.day) ? t('remove.when.wrong') : null;
    };
    this.wrong = new Map(others.map((one) => [one.id, wrongWith(one)]).filter(([, wrong]) => wrong));
    if (this.wrong.size === 0) return this.make(own);
    this.update();
    return toFirstWrong(this.node);
  }

  /** While it works, everything stays as it was, and also if it does not work in the end. */
  async make({ name }) {
    const since = ({ what, day }) => (what === FOREIGN ? 0 : fromDay(day));
    const days = [...this.lost].filter(([, { what }]) => what !== UNKNOWN).map(([id, answer]) => [id, since(answer)]);
    const without = days.length > 0 && { without: Object.fromEntries(days) };
    Object.assign(this, { isWorking: true, hasBegun: true, problem: null });
    this.update();
    try {
      this.kit = (await call('setup.create', { computer_name: name, take_over: true, ...without })).kit;
    } catch (error) {
      Object.assign(this, { isWorking: false, hasBegun: false, problem: error });
      this.update();
      return;
    }
    this.isWorking = false;
    look();
    this.goTo('kit');
  }

  place() {
    const { done } = this.props;
    return h(
      'div',
      { key: 'place', class: 'stack' },
      stepHead(t('renew.done'), t('renew.done.text')),
      list(['renew.done.place', 'renew.done.others', 'renew.done.old']),
      foot(button(t('home.choose_place'), () => done('settings'), { kind: 'main' }), button(t('not_now'), () => done('home'))),
    );
  }
}
