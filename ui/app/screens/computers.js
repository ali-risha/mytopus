// Computers and recovery: which computers have the memory, add one, remove one, and the recovery kit.

import { call } from '../bridge.js';
import { askFirst } from '../lib/dialog.js';
import { focusOn, h, Part, pictureAddress } from '../lib/dom.js';
import { act, live, look } from '../lib/live.js';
import { tell } from '../lib/news.js';
import { go, goInstead, justArrived, linkTo } from '../lib/router.js';
import { backLink, head, Screen } from '../lib/screen.js';
import { clock, date, t } from '../lib/text.js';
import { say, theirs } from '../lib/theirs.js';
import { ABOUT_PAGE, button, decide, Fold, icon, linkButton, loading, note, since, startInField, trouble } from '../lib/ui.js';
import { KeyField, KitSteps } from './kit.js';

const ASK_AGAIN = 2_000;

export class Computers extends Screen {
  computers = this.ask(() => call('computers.list'));

  view({ id }) {
    const page = PAGES.get(id);
    if (page) return h('div', { class: 'screen narrow' }, backLink(linkTo('computers'), t('nav.computers')), h(page, { key: id }));
    return h(
      'div',
      { class: 'screen narrow' },
      head(t('computers.title'), { intro: t('computers.intro'), action: linkButton(t('computers.add'), linkTo('computers', 'add'), { kind: 'main', sign: 'plus' }) }),
      this.computers.show(({ computers }) => this.list(computers)),
      h(
        'section',
        null,
        h('h2', null, t('kit.title')),
        h('p', null, t('kit.why')),
        !live.state.kit_saved && note('warn', t('home.kit'), t('home.kit.hint')),
        h('div', { class: 'actions' }, linkButton(t('kit.new'), linkTo('computers', 'kit'), { sign: 'kit' }), linkButton(t('kit.test'), linkTo('computers', 'test'), { sign: 'check' })),
      ),
    );
  }

  list(computers) {
    const removed = computers.filter((one) => one.removed);
    return [
      h('ul', { class: 'cards', role: 'list' }, computers.filter((one) => !one.removed).map((one) => this.card(one))),
      removed.length > 0 &&
        h(Fold, {
          label: t('computers.removed', { n: removed.length }),
          inside: () => h('ul', { class: 'names' }, removed.map((one) => h('li', { key: one.id }, theirs(one.name)))),
        }),
    ];
  }

  card(computer) {
    const { id, name, this: isThis, added, last_seen: seen } = computer;
    return h(
      'li',
      { key: id, class: 'card computer' },
      icon('computers'),
      h(
        'div',
        null,
        h('h2', null, theirs(name), ' ', isThis && h('span', { class: 'flag calm' }, t('computers.this'))),
        h(
          'p',
          { class: 'meta' },
          h('span', null, t('computers.added', { date: date(added) })),
          !isThis && h('span', null, seen === null ? t('computers.never_seen') : [t('computers.seen'), ' ', since(seen)]),
        ),
      ),
      !isThis && button(t('computers.remove'), () => this.remove(computer), { kind: 'quiet', sign: 'delete', 'aria-label': t('for_one', { action: t('computers.remove'), title: name }) }),
    );
  }

  async remove({ id, name }) {
    const isRemoved = await askFirst({
      title: t('computers.remove.title'),
      text: [say('computers.remove.text', { name }), t('computers.remove.more')],
      yes: t('computers.remove.yes'),
      danger: true,
      act: () => act('computers.remove', { id }),
    });
    if (!isRemoved) return;
    tell(say('computers.remove.done', { name }));
    await this.computers.load();
  }
}

/** Shows a code for another computer, and then asks whether the computer that used it is really theirs. */
class AddComputer extends Part {
  code = null;
  state = 'start';
  name = null;
  error = null;

  closed() {
    clearTimeout(this.timer);
  }

  view() {
    return h('div', { class: 'stack' }, this.step());
  }

  step() {
    if (!live.state.copy.on) {
      return [
        head(t('computers.add')),
        note('info', t('computers.no_copy'), t('computers.no_copy.hint'), linkButton(t('home.choose_place'), linkTo('settings'), { kind: 'main' })),
      ];
    }
    if (this.state === 'asking') return this.question();
    if (this.state === 'waiting') return this.show();
    return [
      head(t('computers.add')),
      this.state === 'expired' && note('warn', t('computers.expired'), t('computers.expired.hint')),
      this.state === 'refused' && note('ok', t('computers.refused'), t('computers.refused.hint')),
      this.error && trouble(this.error),
      h('ol', { class: 'how' }, h('li', null, t('computers.how.1')), h('li', null, t('computers.how.2')), h('li', null, t('computers.how.3'))),
      h('div', { class: 'step-foot' }, button(t(this.state === 'start' ? 'computers.show_code' : 'computers.new_code'), () => this.start(), { kind: 'main' })),
    ];
  }

  show() {
    const { code, qr, until } = this.code;
    return h(
      'div',
      { key: 'show', class: 'stack' },
      h('header', { class: 'head' }, h('h1', { tabindex: -1, focus: true }, t('computers.code')), h('p', { class: 'intro' }, t('computers.code.text'))),
      h(
        'div',
        { class: 'pair-code' },
        h('ol', { class: 'key', role: 'list', dir: 'ltr', 'aria-label': t('computers.code') }, code.split('-').map((group, index) => h('li', { key: index }, group))),
        h('img', { class: 'qr', src: pictureAddress(qr), alt: t('computers.qr') }),
      ),
      h('p', { class: 'hint' }, t('computers.until', { time: clock(until) })),
      this.error && trouble(this.error),
      loading(t('computers.waiting')),
      h('div', { class: 'step-foot' }, linkButton(t('cancel'), linkTo('computers'))),
    );
  }

  question() {
    return h(
      'div',
      // For another name, it is a new question.
      { key: `question ${this.name}`, class: 'card stack' },
      h('h1', { tabindex: -1, focus: true }, t('computers.question')),
      theirs(this.name ?? t('no_title'), 'p', { class: 'big-name' }),
      h('p', null, t('computers.question.text')),
      this.error && trouble(this.error),
      h(
        'div',
        { class: 'step-foot' },
        decide(t('computers.question.yes'), () => this.answer(true), { kind: 'main', sign: 'check' }),
        decide(t('computers.question.no'), () => this.answer(false), { sign: 'close' }),
      ),
    );
  }

  async start() {
    this.error = null;
    try {
      this.code = await call('computers.add_start');
      this.state = 'waiting';
      this.askLater();
    } catch (error) {
      this.error = error;
    }
    this.update();
  }

  askLater() {
    clearTimeout(this.timer);
    this.timer = setTimeout(() => this.ask(), ASK_AGAIN);
  }

  async ask() {
    let answer = { state: this.state, name: this.name };
    try {
      answer = await call('computers.add_status');
      this.error = null;
    } catch (error) {
      this.error = error;
    }
    if (!this.isOpen || (this.state !== 'waiting' && this.state !== 'asking')) return;
    this.name = answer.name;
    if (answer.state === 'done') {
      this.finish();
      return;
    }
    this.state = answer.state;
    if (this.state === 'expired') this.code = null;
    else this.askLater();
    this.update();
  }

  async answer(yes) {
    clearTimeout(this.timer);
    try {
      await act('computers.add_answer', { yes });
    } catch (error) {
      this.error = error;
      this.askLater();
      this.update();
      return;
    }
    this.code = null;
    if (yes) {
      this.finish();
      return;
    }
    this.state = 'refused';
    this.update();
    focusOn(document.querySelector('main h1'));
  }

  finish() {
    clearTimeout(this.timer);
    this.code = null;
    this.state = 'done';
    tell(say('computers.add.done', { name: this.name ?? '' }));
    goInstead('computers');
  }
}

/** A new recovery kit. The old one works until the new one is confirmed. */
class NewKit extends Part {
  kit = null;

  view() {
    const isFirst = !live.state.kit_saved;
    return h(
      'div',
      { class: 'stack kit-page' },
      h('h1', { tabindex: -1, focus: justArrived() }, t('kit.new')),
      this.kit
        ? h(KitSteps, { kit: this.kit, done: () => this.finish() })
        : [
            h('p', null, t(isFirst ? 'kit.new.first' : 'kit.new.text')),
            h('div', { class: 'step-foot' }, button(t('kit.new.go'), () => this.make(), { kind: 'main' }), linkButton(t('cancel'), linkTo('computers'))),
          ],
    );
  }

  async make() {
    this.kit = (await call('recovery.new')).kit;
    this.update();
    focusOn(document.querySelector('main h1'));
  }

  finish() {
    this.kit = null;
    look();
    tell(t('kit.done'));
    go('computers');
  }
}

/** Find out whether a kit that somebody has still works. */
class TestKit extends Part {
  works = null;
  problem = null;

  view() {
    return h(
      'form',
      { onsubmit: () => this.test(), ref: (node) => justArrived() && startInField(node) },
      head(t('kit.test'), { intro: t('kit.test.text'), focus: false }),
      h(KeyField, {
        about: ABOUT_PAGE,
        ref: (field) => {
          this.field = field;
        },
      }),
      h(
        'div',
        { role: 'status' },
        this.works === true && note('ok', t('kit.works'), t('kit.works.hint')),
        this.works === false && note('warn', t('kit.works_not'), t('kit.works_not.hint'), linkButton(t('kit.new'), linkTo('computers', 'kit'))),
      ),
      this.problem && trouble(this.problem),
      h('div', { class: 'step-foot' }, button(t('kit.test.go'), null, { kind: 'main', type: 'submit' }), linkButton(t('back'), linkTo('computers'))),
    );
  }

  async test() {
    this.works = null;
    this.problem = null;
    const key = this.field.take();
    if (!key) {
      this.update();
      return;
    }
    try {
      this.works = (await call('recovery.test', { key })).works;
      if (this.works) this.field.set('');
    } catch (error) {
      // A typing mistake belongs to the field.
      if (error.code === 'wrong') this.field.fail(error);
      else this.problem = error;
    }
    this.update();
  }
}

const PAGES = new Map([
  ['add', AddComputer],
  ['kit', NewKit],
  ['test', TestKit],
]);
