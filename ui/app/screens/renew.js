// A new brain that knows everything this computer knows. It helps when the old one can't be made safe again, for example
// because somebody else has a computer and the recovery kit.

import { call } from '../bridge.js';
import { h, Part } from '../lib/dom.js';
import { look } from '../lib/live.js';
import { t } from '../lib/text.js';
import { theirs } from '../lib/theirs.js';
import { Answer, button, Field, foot, loading, stepHead, Tick, toFirstWrong, trouble, wholePage } from '../lib/ui.js';
import { shutOutBy, whenSeen } from './computers.js';
import { KitSteps } from './kit.js';
import { fromDay, isPossibleDay, lostBetween } from './remove.js';

const list = (texts) => h('ul', { class: 'names' }, texts.map((text) => h('li', { key: text }, t(text))));

/** `leave()` goes back, as long as nothing was done. `done(screen)` opens a screen of the finished app. */
export class NewBrain extends Part {
  step = 'about';
  hasBegun = false;
  /** The computers that somebody else had, by their id: since which day, or nothing if the person does not know it. */
  lost = new Map();
  /** The computers whose day can't be right. */
  wrong = new Set();
  kit = null;
  problem = null;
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
    const isLost = this.lost.has(id);
    return h(Tick, {
      key: id,
      label: theirs(name),
      checked: isLost,
      disabled: this.isWorking,
      onchange: () => {
        if (isLost) this.lost.delete(id);
        else this.lost.set(id, '');
        this.update();
      },
      more: h(
        'div',
        { class: 'stack' },
        by ? h('p', { class: 'meta' }, h('span', null, shutOutBy(by))) : whenSeen(computer),
        isLost &&
          h(Field, {
            ...lostBetween(computer),
            label: t('renew.since'),
            hint: t('renew.since.hint'),
            value: this.lost.get(id),
            wrong: this.wrong.has(id) && t('remove.when.wrong'),
            oninput: (event) => {
              this.lost.set(id, event.target.value);
            },
          }),
      ),
    });
  }

  state() {
    if (this.isWorking) return loading(t('renew.working'));
    return this.problem && trouble(this.problem);
  }

  take(own, others) {
    const isWrong = (one) => this.lost.get(one.id) && !isPossibleDay(one, this.lost.get(one.id));
    this.wrong = new Set(others.filter(isWrong).map(({ id }) => id));
    if (this.wrong.size === 0) return this.make(own);
    this.update();
    return toFirstWrong(this.node);
  }

  /** While it works, everything stays as it was, and also if it does not work in the end. */
  async make({ name }) {
    const days = [...this.lost].map(([id, day]) => [id, fromDay(day)]).filter(([, since]) => since !== null);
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
