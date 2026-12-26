// Computers and recovery: which computers have the memory, add one, remove one, and the recovery kit.

import { call } from '../bridge.js';
import { askFirst } from '../lib/dialog.js';
import { focusOn, h, Part } from '../lib/dom.js';
import { act, live, look } from '../lib/live.js';
import { tell } from '../lib/news.js';
import { go, justArrived, linkTo } from '../lib/router.js';
import { backLink, head, Screen } from '../lib/screen.js';
import { date, t } from '../lib/text.js';
import { say, theirs } from '../lib/theirs.js';
import { ABOUT_PAGE, asWrong, button, Fold, icon, linkButton, note, since, startInField, trouble } from '../lib/ui.js';
import { KeyField, KitSteps } from './kit.js';
import { AddComputer } from './pairing.js';

/** When a computer was added, and when it was there the last time. */
export const whenSeen = ({ this: isThis, added, last_seen: seen }, id) =>
  h(
    'p',
    { class: 'meta', id },
    h('span', null, t('computers.added', { date: date(added) })),
    !isThis && h('span', null, seen === null ? t('computers.never_seen') : [t('computers.seen'), ' ', since(seen)]),
  );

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
    const { id, name, this: isThis } = computer;
    return h(
      'li',
      { key: id, class: 'card computer' },
      icon('computers'),
      h(
        'div',
        null,
        h('h2', null, theirs(name), ' ', isThis && h('span', { class: 'flag calm' }, t('computers.this'))),
        whenSeen(computer),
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

/** Find out whether a kit that somebody has still works, and whether it could bring anything back. */
class TestKit extends Part {
  /** What the program said about the kit. */
  seen = null;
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
      h('div', { role: 'status' }, this.seen && this.result(this.seen)),
      this.problem && trouble(this.problem),
      h('div', { class: 'step-foot' }, button(t('kit.test.go'), null, { kind: 'main', type: 'submit' }), linkButton(t('back'), linkTo('computers'))),
    );
  }

  result({ works, copy, problem }) {
    if (!works) return note('warn', t('kit.works_not'), t('kit.works_not.hint'), linkButton(t('kit.new'), linkTo('computers', 'kit')));
    if (copy === 'off') return note('warn', t('kit.no_copy'), t('kit.no_copy.hint'), linkButton(t('home.choose_place'), linkTo('settings')));
    if (copy === 'failed') return note('warn', t('kit.copy_failed'), problem && asWrong(problem));
    return note('ok', t('kit.works'), t('kit.works.hint'));
  }

  async test() {
    this.seen = null;
    this.problem = null;
    const key = this.field.take();
    if (!key) {
      this.update();
      return;
    }
    try {
      this.seen = await call('recovery.test', { key });
      // The person will try again if the copy could not be opened. Otherwise the test is over.
      if (this.seen.works && this.seen.copy !== 'failed') this.field.set('');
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
