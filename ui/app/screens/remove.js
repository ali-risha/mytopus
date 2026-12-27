// Removing a computer, step by step: what has happened to it, since when it is gone, what follows from that, and what is
// left to do. Nothing changes before the last button. It also works for a computer that is out already, because the person
// can find out later that somebody else had it before.

import { call } from '../bridge.js';
import { h, Part } from '../lib/dom.js';
import { begin } from '../lib/flow.js';
import { act, live } from '../lib/live.js';
import { tell } from '../lib/news.js';
import { linkTo } from '../lib/router.js';
import { date, t } from '../lib/text.js';
import { say, theirs } from '../lib/theirs.js';
import { Answer, button, Field, foot, icon, linkButton, newId, note, stepHead, Tick, toFirstWrong, trouble } from '../lib/ui.js';
import { shutOutBy, whenSeen } from './computers.js';
import { KeyField } from './kit.js';

// What the person can say about it. Only after the first answer nobody has to fear anything.
const OLD = 'old';
const LOST = 'lost';
const UNKNOWN = 'unknown';
const REASONS = new Map([
  [OLD, ['remove.old', 'remove.old.hint']],
  [LOST, ['remove.lost', 'remove.lost.hint']],
  [UNKNOWN, ['remove.unknown', 'remove.unknown.hint']],
]);

/** A time as the value of a field for a day, and back: the start of that day here. */
const asDay = (time) => {
  const day = new Date(time);
  return [day.getFullYear(), day.getMonth() + 1, day.getDate()].map((part) => String(part).padStart(2, '0')).join('-');
};
export function fromDay(text) {
  const [year, month, day] = text.split('-').map(Number);
  return day ? new Date(year, month - 1, day).getTime() : null;
}

/** For the field of a day on which a computer was lost. */
export const lostBetween = ({ added }) => ({ type: 'date', min: asDay(added), max: asDay(Date.now()), className: 'short' });
/** Not every browser holds the person to these days. */
export function isPossibleDay(computer, text) {
  const { min, max } = lostBetween(computer);
  return fromDay(text) !== null && min <= text && text <= max;
}

/**
 * `computer` is from the list. `own` is the id of this computer if it was shut out by that one, and wants to be in again.
 * `leave()` goes back, and `done()` is called when everything is done and said.
 */
export class RemoveComputer extends Part {
  step = 'what';
  why = null;
  /** Whether the person knows the day on which it was lost. */
  knowsDay = null;
  day = '';
  wrong = null;
  /** The computers that it had removed and that the person still has. */
  back = new Set(this.props.own ? [this.props.own] : []);
  withKit = true;
  problem = null;
  told = true;
  group = newId();
  deeds = new Answer(this, () => call('computers.look', this.request));

  /** It was out before the person came here. */
  isOut = this.props.computer.removed && !this.props.computer.contested;

  /** From this time on, nothing counts that it did. Null if everything until now counts. */
  get since() {
    if (this.why === UNKNOWN) return 0;
    return this.why === LOST && this.knowsDay ? fromDay(this.day) : null;
  }

  /** It is out already, and the person does not want to take back anything that it did. */
  get staysAsItIs() {
    return this.isOut && this.since === null && this.back.size === 0;
  }

  get request() {
    const { since } = this;
    const back = [...this.back];
    return { id: this.props.computer.id, ...(since !== null && { since }), ...(back.length > 0 && { back }) };
  }

  get steps() {
    // Who comes here from the page of a computer that is shut out has changed the password already.
    const password = this.why !== OLD && live.state.copy.on && !this.props.own && 'password';
    return ['what', password, this.why === LOST && 'when', 'sure', this.why !== OLD && 'after'].filter(Boolean);
  }

  view() {
    return h(
      'div',
      {
        class: 'steps-page',
        ref: (node) => {
          this.node = node;
        },
      },
      this[this.step](),
    );
  }

  goTo(step) {
    Object.assign(this, { step, wrong: null, problem: null });
    if (step === 'sure') {
      this.deeds.reset();
      this.deeds.load();
    }
    window.scrollTo(0, 0);
    this.update();
  }

  turn(by) {
    const { steps } = this;
    const next = steps[steps.indexOf(this.step) + by];
    if (next) this.goTo(next);
    else this.props.leave();
  }

  /** Something is not filled in yet. */
  miss(text) {
    this.wrong = text;
    this.update();
    toFirstWrong(this.node);
  }

  /** One of several answers. `change` is what this part knows then. */
  choice({ value, isChosen, words: [label, hint], change, wrong = null, more = null }) {
    return h(Tick, {
      key: value,
      type: 'radio',
      name: this.group,
      label: t(label),
      hint: t(hint),
      wrong,
      checked: isChosen,
      onchange: () => {
        Object.assign(this, change, { wrong: null });
        this.update();
      },
      more,
    });
  }

  what() {
    const { computer, own } = this.props;
    const { name, removed_by: by } = computer;
    const reasons = [...REASONS].filter(([value]) => value !== OLD || !(this.isOut || own));
    return h(
      'form',
      { key: 'what', class: 'stack', onsubmit: () => (this.why ? this.turn(1) : this.miss(t('recover.open'))) },
      stepHead(say('remove.title', { name }), this.isOut ? t('remove.is_out') : null),
      this.isOut && by ? h('p', { class: 'meta' }, h('span', null, shutOutBy(by))) : whenSeen(computer),
      h(
        'fieldset',
        { class: 'choices' },
        h('legend', null, t('remove.what')),
        reasons.map(([value, words], index) => this.choice({ value, words, isChosen: this.why === value, change: { why: value }, wrong: index === 0 && this.wrong })),
      ),
      foot(button(t('next'), null, { kind: 'main', type: 'submit' }), button(t(own ? 'back' : 'cancel'), () => this.turn(-1))),
    );
  }

  password() {
    return h(
      'div',
      { key: 'password', class: 'stack' },
      stepHead(t('remove.password'), t('remove.password.text')),
      h('p', null, t('remove.password.settings')),
      foot(button(t('remove.password.done'), () => this.turn(1), { kind: 'main' }), button(t('back'), () => this.turn(-1))),
    );
  }

  when() {
    const { knowsDay, wrong } = this;
    const field = h(Field, {
      ...lostBetween(this.props.computer),
      label: t('remove.when.day'),
      value: this.day,
      wrong,
      oninput: (event) => {
        this.day = event.target.value;
      },
    });
    return h(
      'form',
      { key: 'when', class: 'stack', novalidate: true, onsubmit: () => this.takeDay() },
      stepHead(t('remove.when'), t('remove.when.text')),
      h(
        'fieldset',
        { class: 'choices' },
        h('legend', { class: 'sr' }, t('remove.when')),
        this.choice({
          value: 'day',
          words: ['remove.when.known', 'remove.when.known.hint'],
          isChosen: knowsDay === true,
          change: { knowsDay: true },
          wrong: knowsDay === null && wrong,
          more: knowsDay && field,
        }),
        this.choice({
          value: 'unknown',
          words: ['remove.when.unknown', 'remove.when.unknown.hint'],
          isChosen: knowsDay === false,
          change: { knowsDay: false },
        }),
      ),
      foot(button(t('next'), null, { kind: 'main', type: 'submit' }), button(t('back'), () => this.turn(-1))),
    );
  }

  takeDay() {
    if (this.knowsDay === null) return this.miss(t('recover.open'));
    if (this.knowsDay && !isPossibleDay(this.props.computer, this.day)) return this.miss(t('remove.when.wrong'));
    return this.turn(1);
  }

  sure() {
    const { name } = this.props.computer;
    const { isOut, staysAsItIs } = this;
    const again = button(t('back'), () => this.turn(-1));
    const title = staysAsItIs ? 'remove.same' : isOut ? 'remove.sure.is_out' : 'remove.sure';
    const yes = staysAsItIs ? button(t('next'), null, { kind: 'main', type: 'submit' }) : button(t(isOut ? 'remove.yes.is_out' : 'computers.remove.yes'), null, { kind: 'danger', type: 'submit' });
    return h(
      'form',
      { key: 'sure', class: 'stack', onsubmit: () => this.remove() },
      stepHead(say(title, { name }), staysAsItIs ? t('remove.same.text') : this.whatCounts(name)),
      !isOut && h('p', null, t('computers.remove.more')),
      this.deeds.show((deeds) => {
        const canBeDone = deeds.by !== null || staysAsItIs;
        return [this.whatItDid(name, deeds), canBeDone ? this.sign(deeds) : this.tooLate(), this.problem && trouble(this.problem), foot(canBeDone && yes, again)];
      }),
      !this.deeds.data && foot(again),
    );
  }

  whatCounts(name) {
    const { since } = this;
    if (since === 0) return say('remove.counts.nothing', { name });
    if (since !== null) return say('remove.counts.until', { name, date: h('span', null, date(since)) });
    return this.why === LOST ? say('remove.counts.all', { name }) : say('computers.remove.text', { name });
  }

  /** What it did to the other computers, and what becomes of them now. */
  whatItDid(name, { added, removed, kits, out, back, changes, by }) {
    const { own } = this.props;
    const isIn = back.some(({ id }) => id === own);
    const staying = added.filter(({ id }) => !out.some((one) => one.id === id));
    const names = (computers) => h('ul', { class: 'names' }, computers.map((one) => h('li', { key: one.id }, theirs(one.name))));
    const others = removed.filter(({ id }) => id !== own);
    const ticked = others.filter(({ id }) => this.back.has(id)).length;
    return h(
      'div',
      { class: 'stack' },
      own && by !== null && h('p', null, t(isIn ? 'remove.own' : 'remove.own.not')),
      others.length > 0 && h('fieldset', { class: 'choices' }, h('legend', null, t('computers.remove.back', { n: others.length })), others.map((one) => this.question(one))),
      // What follows from the answer is read out as soon as it is there.
      h(
        'div',
        { class: 'stack', role: 'status' },
        ticked > 0 && h('p', null, say('computers.remove.back.hint', { name, n: ticked })),
        changes > 0 && h('p', null, t('computers.remove.changes', { n: changes })),
        out.length > 0 && [h('p', null, t('computers.remove.out', { n: out.length })), names(out)],
      ),
      staying.length > 0 && [h('p', null, t('computers.remove.added', { n: staying.length })), names(staying)],
      kits.length > 0 && h('p', null, t('computers.remove.kits', { n: kits.length, date: date(Math.max(...kits)) })),
    );
  }

  question({ id, name, at }) {
    return h(Tick, {
      key: id,
      label: theirs(name),
      hint: t('computers.removed.on', { date: date(at) }),
      checked: this.back.has(id),
      onchange: (event) => {
        if (event.target.checked) this.back.add(id);
        else this.back.delete(id);
        this.update();
        return this.deeds.load();
      },
    });
  }

  /** Whether the recovery kit has to sign, or null if the person can choose that. */
  needsKit({ by }) {
    if (this.staysAsItIs) return false;
    if (by === 'kit') return true;
    return this.why !== OLD && live.state.kit_saved ? null : false;
  }

  /** Whoever has the other computer can remove this one with it, but nobody can remove what a kit has said. */
  sign(deeds) {
    const needsKit = this.needsKit(deeds);
    if (needsKit === false) return null;
    const key = h(KeyField, {
      ref: (field) => {
        this.field = field;
      },
    });
    if (needsKit) return h('section', { class: 'stack' }, h('h2', null, t('remove.kit')), h('p', null, t('remove.kit.needed')), key);
    const { withKit } = this;
    return h(
      'fieldset',
      { class: 'choices' },
      h('legend', null, t('remove.kit')),
      this.choice({ value: 'kit', words: ['remove.kit.here', 'remove.kit.here.hint'], isChosen: withKit, change: { withKit: true }, more: withKit && key }),
      this.choice({ value: 'none', words: ['remove.kit.not', 'remove.kit.not.hint'], isChosen: !withKit, change: { withKit: false } }),
    );
  }

  tooLate() {
    return note('problem', t('remove.too_late'), t('remove.too_late.hint'), button(t('renew'), () => begin('renew')));
  }

  async remove() {
    if (this.staysAsItIs) {
      this.goTo('after');
      return;
    }
    const { data } = this.deeds;
    if (!data || data.by === null) return;
    this.problem = null;
    let key = null;
    if (this.needsKit(data) ?? this.withKit) {
      key = this.field.take();
      if (!key) return;
    }
    try {
      const { told } = await act('computers.remove', { ...this.request, ...(key && { key }) });
      this.told = told;
    } catch (error) {
      if (error.code === 'wrong') this.field.fail(error);
      else this.problem = error;
      this.update();
      return;
    }
    if (this.why !== OLD) {
      this.goTo('after');
      return;
    }
    const { name } = this.props.computer;
    if (this.told) tell(say('computers.remove.done', { name }));
    else tell(say('computers.remove.untold', { name }), { level: 'warn' });
    await this.props.done();
  }

  /** The computer is out, but whoever has it still knows what was on it. */
  after() {
    const { own, done, computer } = this.props;
    const { added_by: by } = computer;
    // Whoever has let in a computer that the person does not know is perhaps not in the right hands either.
    const hasHelper = this.why === UNKNOWN && by?.name && by.id !== live.state.computer?.id && by.id !== own;
    const item = (sign, title, text, more) => h('li', { key: title }, icon(sign), h('div', { class: 'stack' }, h('p', null, h('strong', null, t(title)), ' ', t(text)), more));
    return h(
      'div',
      { key: 'after', class: 'stack' },
      stepHead(say('computers.remove.done', { name: computer.name }), t('remove.then')),
      !this.told && note('warn', t('remove.then.untold'), t('remove.then.untold.hint')),
      hasHelper && note('warn', say('remove.then.helper', { name: by.name }), t('remove.then.helper.hint'), !own && linkButton(t('remove.then.helper.look'), linkTo('computers', by.id))),
      h(
        'ul',
        { class: 'then', role: 'list' },
        item('kit', 'remove.then.kit', 'remove.then.kit.text', !own && h('p', null, linkButton(t('kit.new'), linkTo('computers', 'kit'), { sign: 'kit' }))),
        item('tool', 'remove.then.passwords', 'remove.then.passwords.text'),
        item('computers', 'remove.then.others', 'remove.then.others.text'),
        item('memory', 'remove.then.look', 'remove.then.look.text'),
      ),
      foot(button(t('remove.then.done'), () => done(), { kind: 'main' })),
    );
  }
}
