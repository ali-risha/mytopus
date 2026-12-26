// Adding a computer, seen from both sides. The old computer shows a code, and the person types it on the new one. Then both
// show a number. Somebody else who has seen the code can't make both show the same one. So the person compares the two
// numbers and says yes on both computers.

import { call, whenClosed } from '../bridge.js';
import { h, Part, pictureAddress } from '../lib/dom.js';
import { act, live } from '../lib/live.js';
import { tell, tellProblem } from '../lib/news.js';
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
const NO = { yes: false };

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

  /** The next question is not asked any more, and an answer that is still on the way does not count. */
  stop() {
    this.turn += 1;
  }

  askLater() {
    this.stop();
    const { turn } = this;
    setTimeout(() => turn === this.turn && this.askNow(turn), ASK_AGAIN);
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

/** The last yes or no, also of a page that is not open any more. A new code waits for it, or an old no would end the new code. */
let lastWord = null;

/**
 * What both sides have in common: a code that is in use, and a person who says yes or no. `asks` and `tells` are the two
 * requests for that.
 *
 * A yes can be on its way for half a minute. A no still counts in that time and right after it. So only the answer of the
 * program to what the person has said last tells how it ended. Somebody who goes away without a yes says no.
 */
class Pairing extends Part {
  /** The number that is shown now. */
  check = null;
  /** Why the program could not take the answer of the person. */
  error = null;
  /** What the person has said last, as { yes }. */
  said = null;
  /** The program has not answered to it yet. */
  isOnItsWay = false;
  /** Only while a code is in use, see whenClosed(). */
  takeBack = null;
  other = new Listener(
    this,
    () => call(this.asks),
    (answer) => this.hear(answer),
  );

  get isStopping() {
    return this.isOnItsWay && !this.said.yes;
  }

  /** A code is in use now. */
  begin() {
    Object.assign(this, { said: null, isOnItsWay: false });
    this.takeBack = whenClosed(this.tells, NO, () => this.isNoWhenClosed);
    if (this.isOpen) this.other.start();
    else this.closed();
  }

  /** The code is over. */
  end() {
    this.other.stop();
    this.takeBack?.();
    this.takeBack = null;
  }

  /** A no of somebody who does not wait for the answer. */
  leave() {
    this.end();
    lastWord = act(this.tells, NO).catch(() => null);
    return lastWord;
  }

  closed() {
    this.other.stop();
    return this.takeBack && !this.isOnItsWay ? this.leave() : null;
  }

  say(yes) {
    const done = this.settle(yes);
    lastWord = done.catch(() => null);
    return done;
  }

  async settle(yes) {
    const { check } = this;
    const said = { yes };
    this.other.stop();
    Object.assign(this, { said, isOnItsWay: true, error: null });
    this.update();
    const [{ value, reason }] = await Promise.allSettled([act(this.tells, yes ? { yes, check } : NO)]);
    // The person has said something else in the meantime, or it is over.
    if (said !== this.said) return;
    this.isOnItsWay = false;
    if (reason) this.failed(reason, yes);
    else this.heard(value, yes);
    this.update();
    if (this.isOpen) return;
    // Nobody is here to say it once more. But the news are on every screen.
    if (reason) tellProblem(reason);
    await this.closed();
  }

  /**
   * The question of both computers. The title takes the focus and not a button, so that nobody says yes by pressing Enter
   * once more. For another number, it is a new question.
   */
  compare({ hint, text, yes }) {
    const { check, isStopping } = this;
    const error = this.error ?? this.other.error;
    return h(
      'div',
      { key: `compare ${check}`, class: 'stack' },
      h('h1', { tabindex: -1, focus: true, 'aria-describedby': NUMBER }, t('pair.question')),
      showNumber(check),
      hint && h('p', { class: 'hint' }, hint),
      h('p', null, text),
      h('p', null, t('pair.different')),
      error && trouble(error),
      foot(
        // It stays in its place, so that a click on the no never comes down on it.
        decide(yes, () => this.say(true), { kind: 'main', sign: 'check', disabled: isStopping }),
        decide(t('pair.no'), () => this.say(false), { sign: 'close' }),
        this.isOnItsWay && loading(t(isStopping ? 'pair.stopping' : 'pair.meanwhile')),
      ),
    );
  }
}

/** How it can end on the old computer without a new one: the title and the text for each state. */
const ENDS = new Map([
  ['refused', ['computers.refused', 'computers.refused.text']],
  ['withdrawn', ['computers.withdrawn', 'computers.withdrawn.text']],
  ['expired', ['computers.expired', 'computers.expired.text']],
]);

/** The computer that already has the brain. */
export class AddComputer extends Pairing {
  asks = 'computers.add_status';
  tells = 'computers.add_answer';
  step = 'start';
  /** The code with its picture, only as long as it is on the screen. */
  shown = null;

  /** After a yes, nothing more has to be said here. */
  get isNoWhenClosed() {
    return !this.isOnItsWay || this.isStopping;
  }

  /** The person has to know if the other computer was in after all, for example because an earlier yes seemed to fail. */
  async leave() {
    const answer = await super.leave();
    if (answer?.state === 'withdrawn') this.tellEnd(answer.state);
  }

  tellEnd(state) {
    const [title, text] = ENDS.get(state);
    tell(t(title), { level: 'warn', hint: t(text) });
  }

  view() {
    return h('div', { class: 'stack' }, live.state.copy.on ? this.page() : this.noPlace());
  }

  page() {
    if (this.step === 'code') return this.code();
    if (this.step === 'compare') {
      // The other computer has a name too. But it comes from there, so it could say that the number is right.
      return this.compare({ hint: t('computers.question.wait'), text: t('computers.question.text'), yes: t('computers.question.yes') });
    }
    return ENDS.has(this.step) ? this.over() : this.first();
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

  over() {
    const [title, text] = ENDS.get(this.step);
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
      await lastWord;
      this.shown = await call('computers.add_start');
      this.step = 'code';
      this.begin();
    } catch (error) {
      this.error = error;
    }
    this.update();
  }

  /** What the program says about the other computer. Returns whether the question is still open. */
  hear({ state, name, check }) {
    if (state === 'asking') this.goTo('compare', { check });
    // A no that did not arrive has to be said again, also if an earlier yes has worked by now.
    if (state === 'waiting' || state === 'asking' || (state === 'done' && this.said?.yes === false)) return true;
    this.end();
    if (state === 'done') {
      tell(say('computers.add.done', { name: name ?? '' }));
      if (this.isOpen) goInstead('computers');
    } else if (this.isOpen) {
      this.goTo(state);
    } else if (this.said.yes || state === 'withdrawn') {
      // With a no, everything else is what the person wants.
      this.tellEnd(state);
    }
    return false;
  }

  heard(state) {
    if (this.hear(state)) this.other.start();
  }

  failed(error) {
    this.error = error;
    this.other.start();
  }

  /** The code is only on its own page. What went wrong with a click stays as long as the question. */
  goTo(step, more) {
    if (step !== this.step) this.error = null;
    Object.assign(this, more, { step, shown: null });
  }
}

/** The code as the program wants it. O, I and L are not used in codes, because they look like 0 and 1. */
const lettersOf = (code) => code.toUpperCase().replace(/O/g, '0').replace(/[IL]/g, '1').replace(/[^0-9A-Z]/g, '');

/** Errors that end it on the new computer after a no: the no came too late, or there is nothing to stop any more. */
const STOPPED = new Map([
  ['exists', 'added'],
  ['not_ready', 'refused'],
]);

/** The new computer, as a step of the set-up, see there. `next()` goes on once the brain is here. */
export class JoinStep extends Pairing {
  asks = 'setup.join_status';
  tells = 'setup.join_answer';
  /** It only gets in as long as this page asks for it. So also after a yes, nobody comes any more. */
  isNoWhenClosed = true;
  step = 'type';
  code = '';
  /** What is wrong with the code in the field. */
  wrong = null;
  /** The last code was used, so it does not work again. */
  isUsed = false;
  /** The number to which the person has said yes here. */
  agreed = null;

  view({ back }) {
    return h('div', null, this.page(back));
  }

  page(back) {
    switch (this.step) {
      case 'wait':
        return this.wait();
      case 'compare':
        return this.compare({ text: t('setup.compare.text'), yes: t('setup.compare.yes') });
      case 'agreed':
        return this.thenThere();
      case 'refused':
        return this.refused();
      case 'added':
        return this.added();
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
      foot(button(t('cancel'), () => this.cancel())),
    );
  }

  thenThere() {
    const error = this.error ?? this.other.error;
    return h(
      'div',
      { key: 'agreed', class: 'stack' },
      stepHead(t('setup.agreed')),
      showNumber(this.agreed),
      h('p', null, t('setup.agreed.text')),
      this.isStopping ? loading(t('pair.stopping')) : this.said.yes && loading(t('pair.waiting')),
      error && trouble(error),
      foot(button(t('setup.agreed.stop'), () => this.say(false))),
    );
  }

  added() {
    return h(
      'div',
      { key: 'added', class: 'stack' },
      stepHead(t('setup.added'), t('setup.added.text')),
      h('p', null, t('setup.added.remove')),
      foot(button(t('next'), () => this.props.next(), { kind: 'main' })),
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
        await lastWord;
        await call('setup.join_start', { code: letters.match(/.{5}/g).join('-'), ...asRequest(choice), computer_name: name, ...aside });
        this.goTo('wait', { code: '', agreed: null });
        this.begin();
        return;
      } catch (error) {
        if (error.code === 'wrong') this.wrong = asWrong(error);
        else this.error = error;
      }
    }
    this.update();
    if (this.wrong) toFirstWrong(this.node);
  }

  /** What the program says about the other computer. Returns whether it goes on. */
  hear({ state, check }) {
    // Right after the yes, an older answer can still come in.
    if (state === 'asking' && check !== this.agreed) this.goTo('compare', { check });
    if (state === 'waiting' || state === 'asking') return true;
    this.end();
    if (state === 'ready') this.props.next();
    else if (state === 'refused') this.goTo('refused');
    else this.goTo('type', { isUsed: true });
    return false;
  }

  heard(_, yes) {
    if (yes) {
      this.goTo('agreed', { agreed: this.check });
      this.other.start();
    } else {
      this.end();
      this.goTo('refused');
    }
  }

  failed(error, yes) {
    if (!yes && STOPPED.has(error.code)) {
      this.end();
      this.goTo(STOPPED.get(error.code));
      return;
    }
    this.error = error;
    // Each question to the program is also a step into the brain. After a no there is none, even if it did not arrive.
    if (yes) this.other.start();
  }

  /** There was no question yet, so there is nothing to wait for. */
  cancel() {
    this.leave();
    this.goTo('type', { isUsed: true });
  }
}
