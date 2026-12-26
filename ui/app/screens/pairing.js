// Adding a computer, seen from both sides. The old computer shows a code, and the person types it on the new one. Then both
// show a number. Somebody else who has seen the code can't make both show the same one. So the person compares the two
// numbers and says yes on both computers.

import { call } from '../bridge.js';
import { h, Part, pictureAddress } from '../lib/dom.js';
import { act, live } from '../lib/live.js';
import { tell } from '../lib/news.js';
import { goInstead, linkTo } from '../lib/router.js';
import { head } from '../lib/screen.js';
import { clock, t } from '../lib/text.js';
import { say } from '../lib/theirs.js';
import { ABOUT_PAGE, asWrong, button, decide, Field, foot, linkButton, loading, note, startInField, stepHead, toFirstWrong, trouble } from '../lib/ui.js';
import { asRequest } from './place.js';

const ASK_AGAIN = 2_000;
const CODE_LETTERS = 25;
const CODE_LOOKS_LIKE = 'XXXXX-XXXXX-XXXXX-XXXXX-XXXXX';
const NUMBER = 'number-to-compare';

/** Asks the program again and again what the other computer says. `hear(answer)` returns whether to go on. */
class Listener {
  /** Why the program could not say anything the last time. */
  error = null;
  turn = 0;

  constructor(part, ask, hear) {
    this.part = part;
    this.ask = ask;
    this.hear = hear;
  }

  start() {
    this.error = null;
    this.askLater();
  }

  /** An answer that is still on the way does not count any more. */
  stop() {
    this.turn += 1;
    clearTimeout(this.timer);
  }

  askLater() {
    this.stop();
    const { turn } = this;
    this.timer = setTimeout(() => this.askNow(turn), ASK_AGAIN);
  }

  async askNow(turn) {
    let answer = null;
    let error = null;
    try {
      answer = await this.ask();
    } catch (problem) {
      error = problem;
    }
    if (turn !== this.turn) return;
    this.error = error;
    if (error || this.hear(answer)) this.askLater();
    this.part.update();
  }
}

/** The number, as large as it has to be to compare it from one screen to the other. A screen reader says every digit. */
const showNumber = (check) =>
  h(
    'p',
    { class: 'same-number', id: NUMBER, dir: 'ltr' },
    h('span', { 'aria-hidden': 'true' }, check),
    h('span', { class: 'sr' }, check.split(' ').map((half) => [...half].join(' ')).join(', ')),
  );

/**
 * Both computers ask this. The title takes the focus and not a button, so that nobody says yes by pressing Enter once
 * more.
 */
const compare = ({ key, check, hint, text, yes, answer, error }) =>
  h(
    'div',
    { key: `compare ${key}`, class: 'stack' },
    h('h1', { tabindex: -1, focus: true, 'aria-describedby': NUMBER }, t('pair.question')),
    showNumber(check),
    hint && h('p', { class: 'hint' }, hint),
    h('p', null, text),
    h('p', null, t('pair.different')),
    error && trouble(error),
    foot(decide(yes, () => answer(true), { kind: 'main', sign: 'check' }), decide(t('pair.no'), () => answer(false), { sign: 'close' })),
  );

/** The computer that already has the brain. */
export class AddComputer extends Part {
  step = 'start';
  /** The code with its picture, only as long as it is on the screen. */
  shown = null;
  name = null;
  check = null;
  error = null;
  /** The no that is still on its way to the other computer. */
  no = null;
  other = new Listener(
    this,
    () => call('computers.add_status'),
    (answer) => this.hear(answer),
  );

  closed() {
    this.other.stop();
  }

  view() {
    return h('div', { class: 'stack' }, live.state.copy.on ? this.page() : this.noPlace());
  }

  page() {
    switch (this.step) {
      case 'code':
        return this.code();
      case 'compare':
        return this.question();
      case 'refused':
        return this.over('computers.refused', 'computers.refused.text');
      case 'expired':
        return this.over('computers.expired', 'computers.expired.text');
      default:
        return this.first();
    }
  }

  noPlace() {
    return [
      head(t('computers.add')),
      note('info', t('computers.no_copy'), t('computers.no_copy.hint'), linkButton(t('home.choose_place'), linkTo('settings'), { kind: 'main' })),
    ];
  }

  first() {
    const how = ['computers.how.1', 'computers.how.2', 'computers.how.3', 'computers.how.4'];
    return [
      head(t('computers.add')),
      h('ol', { class: 'how' }, how.map((key) => h('li', { key }, t(key)))),
      this.error && trouble(this.error),
      foot(button(t('computers.show_code'), () => this.start(), { kind: 'main' })),
    ];
  }

  code() {
    const { code, qr, until } = this.shown;
    return h(
      'div',
      { key: 'code', class: 'stack' },
      h('header', { class: 'head' }, stepHead(t('computers.code'), t('computers.code.text'))),
      h(
        'div',
        { class: 'pair-code' },
        h('ol', { class: 'key', role: 'list', dir: 'ltr', 'aria-label': t('computers.code') }, code.split('-').map((group, index) => h('li', { key: index }, group))),
        h('img', { class: 'qr', src: pictureAddress(qr), alt: t('computers.qr') }),
      ),
      h('p', { class: 'hint' }, t('computers.until', { time: clock(until) })),
      this.other.error && trouble(this.other.error),
      loading(t('pair.waiting')),
      foot(linkButton(t('cancel'), linkTo('computers'))),
    );
  }

  question() {
    const { name, check } = this;
    return compare({
      // For another name or number, it is a new question.
      key: `${check} ${name}`,
      check,
      hint: t('computers.question.wait'),
      text: say('computers.question.text', { name }),
      yes: t('computers.question.yes'),
      answer: (yes) => (yes ? this.letIn() : this.refuse()),
      error: this.error ?? this.other.error,
    });
  }

  over(title, text) {
    return h(
      'div',
      { key: this.step, class: 'stack' },
      h('header', { class: 'head' }, stepHead(t(title), t(text))),
      this.error && trouble(this.error),
      foot(button(t('computers.new_code'), () => this.start(), { kind: 'main' }), linkButton(t('cancel'), linkTo('computers'))),
    );
  }

  async start() {
    this.error = null;
    try {
      await this.no;
      this.shown = await call('computers.add_start');
      this.step = 'code';
      if (this.isOpen) this.other.start();
    } catch (error) {
      this.error = error;
    }
    this.update();
  }

  hear({ state, name, check }) {
    if (state === 'done') {
      this.finish(name);
      return false;
    }
    if (state === 'asking') this.goTo('compare', { name, check });
    else if (state !== 'waiting') this.goTo(state);
    return state === 'asking' || state === 'waiting';
  }

  /** The code is only on its own page. What went wrong with a click stays as long as the question. */
  goTo(step, more) {
    if (step !== this.step) this.error = null;
    Object.assign(this, more, { step, shown: null });
  }

  async letIn() {
    const { name, check } = this;
    this.other.stop();
    this.error = null;
    try {
      await act('computers.add_answer', { yes: true, check });
      this.finish(name);
    } catch (error) {
      // The person could have said no while the yes was on its way.
      if (!this.isOpen || this.step !== 'compare') return;
      this.error = error;
      this.other.start();
      this.update();
    }
  }

  /** Without a yes nothing is shared. So it is over at once, even if the no takes a while to get to the other computer. */
  refuse() {
    this.other.stop();
    this.no = call('computers.add_answer', { yes: false }).catch(() => null);
    this.goTo('refused');
    this.update();
  }

  finish(name) {
    tell(say('computers.add.done', { name: name ?? '' }));
    if (this.isOpen) goInstead('computers');
  }
}

/** The code as the program wants it. O, I and L are not used in codes, because they look like 0 and 1. */
const lettersOf = (code) => code.toUpperCase().replace(/O/g, '0').replace(/[IL]/g, '1').replace(/[^0-9A-Z]/g, '');

/** The new computer, as a step of the set-up, see there. `next()` goes on once the brain is here. */
export class JoinStep extends Part {
  step = 'type';
  code = '';
  /** What is wrong with the code in the field. */
  wrong = null;
  /** The last code was used, so it does not work again. */
  isUsed = false;
  check = null;
  /** The number to which the person has said yes here. */
  agreed = null;
  error = null;
  /** The no that is still on its way to the other computer. */
  no = null;
  other = new Listener(
    this,
    () => call('setup.join_status'),
    (answer) => this.hear(answer),
  );

  closed() {
    this.other.stop();
  }

  view({ back }) {
    return h('div', null, this.page(back));
  }

  page(back) {
    switch (this.step) {
      case 'wait':
        return this.wait();
      case 'compare':
        return this.question();
      case 'agreed':
        return this.thenThere();
      case 'refused':
        return this.refused();
      default:
        return this.type(back);
    }
  }

  type(back) {
    return h(
      'form',
      {
        key: 'type',
        onsubmit: () => this.go(),
        ref: (node) => {
          this.node = node;
          startInField(node);
        },
      },
      stepHead(t('setup.code'), t('setup.code.text'), false),
      this.isUsed && h('div', { id: 'code-used' }, note('warn', t('setup.code.used'), t('setup.code.again'))),
      h(Field, {
        label: t('setup.code.label'),
        about: this.isUsed ? 'code-used' : ABOUT_PAGE,
        className: 'code',
        value: this.code,
        wrong: this.wrong,
        placeholder: CODE_LOOKS_LIKE,
        autocomplete: 'off',
        autocapitalize: 'characters',
        spellcheck: 'false',
        dir: 'ltr',
        oninput: (event) => {
          this.code = event.target.value;
        },
      }),
      this.error && trouble(this.error),
      foot(button(t('next'), null, { kind: 'main', type: 'submit' }), button(t('back'), back)),
    );
  }

  wait() {
    return h(
      'div',
      { key: 'wait', class: 'stack' },
      stepHead(t('setup.wait'), t('setup.wait.text')),
      loading(t('pair.waiting')),
      this.other.error && trouble(this.other.error),
      foot(button(t('cancel'), () => this.stop('type'))),
    );
  }

  question() {
    const { check } = this;
    return compare({
      key: check,
      check,
      text: t('setup.compare.text'),
      yes: t('setup.compare.yes'),
      answer: (yes) => (yes ? this.agree() : this.stop('refused')),
      error: this.error ?? this.other.error,
    });
  }

  thenThere() {
    return h(
      'div',
      { key: 'agreed', class: 'stack' },
      stepHead(t('setup.agreed')),
      showNumber(this.agreed),
      h('p', null, t('setup.agreed.text')),
      loading(t('pair.waiting')),
      this.other.error && trouble(this.other.error),
      foot(button(t('setup.agreed.stop'), () => this.stop('refused'))),
    );
  }

  refused() {
    const steps = ['setup.refused.1', 'setup.refused.2', 'setup.refused.3'];
    return h(
      'div',
      { key: 'refused', class: 'stack' },
      stepHead(t('setup.refused'), t('setup.refused.text')),
      h('ol', { class: 'how' }, steps.map((key) => h('li', { key }, t(key)))),
      foot(button(t('setup.refused.go'), () => this.goTo('type'), { kind: 'main' })),
    );
  }

  goTo(step, more) {
    if (step !== this.step) this.error = null;
    Object.assign(this, more, { step });
    this.update();
  }

  async go() {
    const letters = lettersOf(this.code);
    const { name, choice, aside } = this.props;
    this.isUsed = false;
    this.error = null;
    this.wrong = letters.length === CODE_LETTERS ? null : t('setup.code.length', { n: letters.length });
    if (!this.wrong) {
      try {
        await this.no;
        await call('setup.join_start', { code: letters.match(/.{5}/g).join('-'), ...asRequest(choice), computer_name: name, ...aside });
        if (this.isOpen) this.other.start();
        this.goTo('wait', { code: '', agreed: null });
        return;
      } catch (error) {
        if (error.code === 'wrong') this.wrong = asWrong(error);
        else this.error = error;
      }
    }
    this.update();
    if (this.wrong) toFirstWrong(this.node);
  }

  hear({ state, check }) {
    if (state === 'ready') {
      this.props.next();
      return false;
    }
    if (state === 'refused' || state === 'expired') {
      this.goTo(state === 'refused' ? 'refused' : 'type', { isUsed: state === 'expired' });
      return false;
    }
    // Right after the yes, an older answer can still come in.
    if (state === 'asking' && check !== this.agreed) this.goTo('compare', { check });
    return true;
  }

  async agree() {
    const { check } = this;
    this.other.stop();
    this.error = null;
    let problem = null;
    try {
      await call('setup.join_answer', { yes: true, check });
    } catch (error) {
      problem = error;
    }
    // The person could have said no while the yes was on its way.
    if (!this.isOpen || this.step !== 'compare') return;
    if (problem) this.goTo('compare', { error: problem });
    else this.goTo('agreed', { agreed: check });
    this.other.start();
  }

  /** Here it is over at once. If the other computer does not hear of it, the person can say no there. */
  stop(step) {
    this.other.stop();
    this.no = call('setup.join_answer', { yes: false }).catch(() => null);
    this.goTo(step, { isUsed: step === 'type' });
  }
}
