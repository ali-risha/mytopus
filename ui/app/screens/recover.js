// Get the brain back with the recovery kit. The kit opens the encrypted copy. Then the person says which of the old
// computers they still have. The others are shut out, because somebody else could have them now.

import { call } from '../bridge.js';
import { h, Part } from '../lib/dom.js';
import { tell } from '../lib/news.js';
import { t } from '../lib/text.js';
import { say, theirs } from '../lib/theirs.js';
import { ABOUT_PAGE, button, foot, loading, newId, note, startInField, stepHead, Tick, toFirstWrong, trouble } from '../lib/ui.js';
import { whenSeen } from './computers.js';
import { KeyField } from './kit.js';
import { asRequest } from './place.js';

// What the person can say about an old computer. Only with the first answer it stays in the brain.
const MINE = 'mine';
const GONE = 'gone';
const ANSWERS = new Map([
  [MINE, 'recover.mine'],
  [GONE, 'recover.gone'],
  // It is in the list under its old name, for example because Windows was installed again.
  ['this', 'recover.this'],
]);

// Why the copy has to be opened once more, for the errors that mean this: what has happened, and what to do.
const ONCE_MORE = new Map([
  ['not_ready', ['recover.again', 'recover.again.hint']],
  ['not_found', ['recover.again', 'recover.again.hint']],
  ['changed', ['recover.changed', 'recover.changed.hint']],
]);

/** A step of the set-up, see there. Once the brain is here, `next()` gets the names of the computers that are lost. */
export class RecoverStep extends Part {
  step = 'key';
  /** It stays until this step is over, because the copy may have to be opened again. */
  key = '';
  computers = [];
  /** The names of computers of which not everything has arrived in the copy. */
  missing = [];
  /** There are also files that nobody can read yet, so they could be from any computer. */
  isUnread = false;
  /** What the person said about each computer, by its id. */
  answers = new Map();
  isIncomplete = false;
  /** What the page is waiting for while the program opens the copy. */
  opening = null;
  /** The copy was open already, but it has to be opened again. The two texts say why, see ONCE_MORE. */
  again = null;
  problem = null;
  group = newId();

  view({ back }) {
    return h('div', null, this.page(back));
  }

  page(back) {
    switch (this.step) {
      case 'missing':
        return this.notAll();
      case 'computers':
        return this.which();
      default:
        return this.type(back);
    }
  }

  type(back) {
    const { again } = this;
    return h(
      'form',
      // With a reason to type it again, it is a new page, so that it begins in the field and a screen reader says why.
      { key: `key ${again}`, onsubmit: () => this.go(), ref: startInField },
      stepHead(t('setup.key'), t('setup.key.text'), false),
      again && h('div', { id: 'key-again' }, note('warn', ...again.map((text) => t(text)))),
      h(KeyField, {
        about: again ? 'key-again' : ABOUT_PAGE,
        start: this.key,
        ref: (field) => {
          this.field = field;
        },
      }),
      this.state(),
      foot(button(t('next'), null, { kind: 'main', type: 'submit' }), button(t('back'), back)),
    );
  }

  notAll() {
    const { missing, isUnread } = this;
    const hasNames = missing.length > 0;
    return h(
      'div',
      { key: 'missing', class: 'stack' },
      stepHead(t('recover.missing'), hasNames ? t('recover.missing.text', { n: missing.length }) : t('recover.unread')),
      hasNames && h('ul', { class: 'names' }, missing.map((name, index) => h('li', { key: index }, theirs(name)))),
      hasNames && isUnread && h('p', null, t('recover.unread')),
      h('p', null, t('recover.missing.wait')),
      h('p', null, t('recover.missing.later')),
      this.state(),
      foot(
        button(t('recover.missing.look'), () => this.open(), { kind: 'main' }),
        // Not while the program looks again, because it may find one more computer that the person has to know of.
        !this.opening && button(t('recover.missing.go'), () => this.ask()),
        button(t('back'), () => this.goTo('key')),
      ),
    );
  }

  which() {
    const { computers, answers } = this;
    const isLost = computers.some(({ id }) => answers.get(id) === GONE);
    return h(
      'form',
      {
        key: 'computers',
        onsubmit: () => this.finish(),
        ref: (node) => {
          this.node = node;
        },
      },
      stepHead(t('recover.computers', { n: computers.length }), t('recover.computers.text')),
      computers.map((computer) => this.question(computer)),
      h('div', { role: 'status' }, isLost && note('warn', t('recover.password'), t('recover.password.hint'))),
      this.problem && trouble(this.problem, button(t('again'), null, { type: 'submit' })),
      foot(button(t('next'), null, { kind: 'main', type: 'submit' }), button(t('back'), () => this.goTo('key'))),
    );
  }

  question(computer) {
    const { id, name } = computer;
    const answer = this.answers.get(id);
    const seen = `${this.group}-${this.computers.indexOf(computer)}`;
    const choices = [...ANSWERS].map(([value, label], index) =>
      h(Tick, {
        key: value,
        type: 'radio',
        name: seen,
        label: t(label),
        wrong: this.isIncomplete && !answer && index === 0 ? t('recover.open') : null,
        checked: answer === value,
        onchange: () => {
          this.answers.set(id, value);
          this.update();
        },
      }),
    );
    return h(
      'div',
      { key: id, class: 'card' },
      h('fieldset', { class: 'which', 'aria-describedby': seen }, h('legend', null, theirs(name)), whenSeen(computer, seen), choices),
    );
  }

  /** What went wrong, or that it takes a while. */
  state() {
    if (this.opening) return loading(t('recover.loading'));
    return this.problem && trouble(this.problem);
  }

  goTo(step, again = null) {
    Object.assign(this, { step, again, isIncomplete: false, opening: null, problem: null });
    window.scrollTo(0, 0);
    this.update();
  }

  /** What is wrong with the key is said at its field. */
  fail(problem) {
    if (problem.code === 'wrong') {
      this.goTo('key');
      this.field.fail(problem);
    } else {
      this.problem = problem;
      this.update();
    }
  }

  async go() {
    const key = this.field.take();
    if (!key) return;
    this.key = key;
    await this.open();
  }

  /** The program fetches the whole copy for this. It changes nothing there yet. */
  async open() {
    const { choice, aside } = this.props;
    const opening = {};
    Object.assign(this, { opening, problem: null });
    this.update();
    let found = null;
    let problem = null;
    try {
      found = await call('setup.recover_open', { key: this.key, ...asRequest(choice), ...aside });
    } catch (error) {
      problem = error;
    }
    // The person has gone back in the meantime.
    if (!this.isOpen || this.opening !== opening) return;
    this.opening = null;
    if (found) await this.see(found);
    else this.fail(problem);
  }

  async see({ computers, missing, incomplete: isUnread }) {
    const wasMissing = this.step === 'missing';
    Object.assign(this, { computers, missing, isUnread });
    if (missing.length === 0 && !isUnread) {
      await this.ask();
      return;
    }
    if (wasMissing) tell(t('recover.missing.still'));
    this.goTo('missing');
  }

  /** The question about the old computers, if there are any. */
  async ask() {
    if (this.computers.length > 0) this.goTo('computers');
    else await this.finish();
  }

  async finish() {
    const { computers, answers } = this;
    const { name, next } = this.props;
    this.problem = null;
    this.isIncomplete = computers.some(({ id }) => !answers.has(id));
    this.update();
    if (this.isIncomplete) {
      toFirstWrong(this.node);
      return;
    }
    const remove = computers.filter(({ id }) => answers.get(id) !== MINE).map(({ id }) => id);
    try {
      await call('setup.recover', { computer_name: name, remove });
    } catch (error) {
      if (ONCE_MORE.has(error.code)) this.goTo('key', ONCE_MORE.get(error.code));
      else this.fail(error);
      return;
    }
    const lost = computers.filter(({ id }) => answers.get(id) === GONE).map((one) => one.name);
    for (const one of lost) tell(say('recover.done', { name: one }));
    next(lost);
  }
}
