// Somebody else has shut out this computer, with another one of the person or with their recovery kit. With the kit, the
// person decides here who belongs to the brain.

import { call } from '../bridge.js';
import { h, Part } from '../lib/dom.js';
import { begin } from '../lib/flow.js';
import { live, look } from '../lib/live.js';
import { date, t } from '../lib/text.js';
import { theirs } from '../lib/theirs.js';
import { Answer, button, foot, note, stepHead, wholePage } from '../lib/ui.js';
import { shutOutBy } from './computers.js';
import { RemoveComputer } from './remove.js';

/** `leave()` goes back to the page that says that this computer is out. `done()` opens the finished app. */
export class Regain extends Part {
  step = 'password';
  /** The id of the computer that is being removed. */
  chosen = null;
  /** Something was changed, or is about to be. */
  hasBegun = false;
  /** One of them is out now, but this computer still is, too. */
  isStillOut = false;
  doers = live.state.removed_by;
  computers = new Answer(this, () => call('computers.list'));

  opened() {
    document.title = t('app.title', { screen: t('regain'), app: t('app.name') });
    this.computers.load();
  }

  goTo(step) {
    this.step = step;
    window.scrollTo(0, 0);
    this.update();
  }

  view() {
    return wholePage('asking', this.step === 'password' ? this.password() : this.computers.show(({ computers }) => this.page(computers)));
  }

  password() {
    const { leave } = this.props;
    return h(
      'div',
      { key: 'password', class: 'stack' },
      stepHead(t('regain'), t('regain.text')),
      h('h2', null, t('remove.password')),
      h('p', null, t('remove.password.text')),
      foot(button(t('remove.password.done'), () => this.goTo('who'), { kind: 'main' }), button(t('back'), leave)),
    );
  }

  page(computers) {
    const own = computers.find((one) => one.this);
    const others = computers.filter(({ id }) => id !== own.id && this.doers.some((doer) => doer.id === id));
    const chosen = others.find(({ id }) => id === this.chosen);
    if (this.step !== 'remove' || !chosen) return this.who(others);
    return h(RemoveComputer, {
      key: chosen.id,
      computer: chosen,
      own: own.id,
      leave: () => {
        this.hasBegun = this.isStillOut;
        this.goTo('who');
      },
      done: () => this.next(),
    });
  }

  who(others) {
    const kit = this.doers.find(({ name }) => name === null);
    return h(
      'div',
      { key: `who ${this.isStillOut}`, class: 'stack' },
      stepHead(t(this.isStillOut ? 'regain.still' : 'regain.who'), t(others.length > 0 ? 'regain.who.text' : 'regain.nobody')),
      others.length > 0 && h('ul', { class: 'cards', role: 'list' }, others.map((one) => this.card(one))),
      kit && note('warn', shutOutBy(kit), t('regain.kit')),
      note('info', t('regain.else'), t('regain.else.hint'), button(t('renew'), () => begin('renew'))),
      foot(button(t('back'), () => (this.isStillOut ? this.props.leave() : this.goTo('password')))),
    );
  }

  card(computer) {
    const { id, name } = computer;
    const { at } = this.doers.find((one) => one.id === id);
    const action = t('computers.remove');
    return h(
      'li',
      { key: id, class: 'card stack' },
      h('h2', null, theirs(name)),
      h('p', { class: 'meta' }, h('span', null, t('regain.by', { date: date(at) }))),
      h('div', { class: 'actions' }, button(action, () => this.choose(id), { kind: 'danger', 'aria-label': t('for_one', { action, title: name }) })),
    );
  }

  choose(id) {
    this.chosen = id;
    this.hasBegun = true;
    this.goTo('remove');
  }

  /** Two others can have shut out this computer. Then it is only in again when both are decided. */
  async next() {
    await look();
    if (live.state?.phase === 'ready') {
      this.props.done();
      return;
    }
    this.isStillOut = true;
    this.doers = live.state?.removed_by ?? this.doers;
    await this.computers.load();
    this.goTo('who');
  }
}
