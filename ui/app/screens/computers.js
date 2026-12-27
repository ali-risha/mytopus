// Computers and recovery: which computers have the memory, add one, remove one, and the recovery kit.

import { call } from '../bridge.js';
import { focusOn, h, Part } from '../lib/dom.js';
import { begin } from '../lib/flow.js';
import { live, look } from '../lib/live.js';
import { tell } from '../lib/news.js';
import { go, justArrived, linkTo } from '../lib/router.js';
import { backLink, gone, head, Screen } from '../lib/screen.js';
import { date, t } from '../lib/text.js';
import { say, theirs } from '../lib/theirs.js';
import { ABOUT_PAGE, asWrong, button, Fold, icon, linkButton, note, programNote, since, startInField, trouble } from '../lib/ui.js';
import { KeyField, KitSteps } from './kit.js';
import { AddComputer } from './pairing.js';
import { RemoveComputer } from './remove.js';

/** When a computer was added, and when it was there the last time. */
export const whenSeen = ({ this: isThis, added, last_seen: seen }, id) =>
  h(
    'p',
    { class: 'meta', id },
    h('span', null, t('computers.added', { date: date(added) })),
    !isThis && h('span', null, seen === null ? t('computers.never_seen') : [t('computers.seen'), ' ', since(seen)]),
  );

/** Who has shut out a computer, and when. A recovery kit has no name. */
export const shutOutBy = ({ name, at }) =>
  name === null ? t('computers.removed.kit', { date: date(at) }) : say('computers.removed.by', { name, date: h('span', null, date(at)) });

/** As long as the person has to decide, a computer is only shut out. */
const isGone = ({ removed, contested }) => removed && !contested;

export class Computers extends Screen {
  computers = this.ask(() => call('computers.list'));

  view({ id }) {
    const page = PAGES.get(id);
    if (id) {
      const inside = page ? h(page, { key: id }) : this.computers.show(({ computers }) => this.removing(computers.find((one) => one.id === id)));
      return h('div', { class: 'screen narrow' }, backLink(linkTo('computers'), t('nav.computers')), inside);
    }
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
      h(Fold, {
        label: t('computers.worst'),
        inside: () =>
          h(
            'div',
            { class: 'stack' },
            h('p', null, t('renew.text')),
            h('div', { class: 'actions' }, button(t('renew'), () => begin('renew'))),
            h('p', null, t('switch.offer')),
            h('div', { class: 'actions' }, button(t('switch'), () => begin('move'))),
          ),
      }),
    );
  }

  /** Nobody can remove the computer in front of them. */
  removing(computer) {
    if (!computer || computer.this) return gone(t('computers.gone'));
    const leave = () => go('computers');
    return h(RemoveComputer, { key: computer.id, computer, leave, done: leave });
  }

  list(computers) {
    const removed = computers.filter(isGone);
    const present = computers.filter((one) => !isGone(one));
    const question = present.some((one) => one.contested) && live.state.notices.find(({ id }) => id === 'contested');
    return [
      question && programNote(question.level, question),
      h('ul', { class: 'cards', role: 'list' }, present.map((one) => this.card(one))),
      removed.length > 0 &&
        h(Fold, {
          label: t('computers.removed', { n: removed.length }),
          inside: () =>
            h('ul', { class: 'names' }, removed.map(({ id, name, removed_by: by }) =>
              h(
                'li',
                { key: id },
                theirs(name),
                by && h('p', { class: 'meta' }, h('span', null, shutOutBy(by))),
                h('p', null, h('a', { href: linkTo('computers', id), 'aria-label': t('for_one', { action: t('computers.had_it'), title: name }) }, t('computers.had_it'))),
              ),
            )),
        }),
    ];
  }

  card(computer) {
    const { id, name, this: isThis, contested, removed_by: by } = computer;
    return h(
      'li',
      { key: id, class: 'card computer' },
      icon('computers'),
      h(
        'div',
        null,
        h('h2', null, theirs(name), ' ', isThis && h('span', { class: 'flag calm' }, t('computers.this')), contested && h('span', { class: 'flag' }, t('computers.contested'))),
        whenSeen(computer),
        contested && by && h('p', { class: 'meta' }, h('span', null, shutOutBy(by))),
      ),
      !isThis && linkButton(t('computers.remove'), linkTo('computers', id), { kind: 'quiet', sign: 'delete', label: t('for_one', { action: t('computers.remove'), title: name }) }),
    );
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
        ? h(KitSteps, { kit: this.kit, done: (told) => this.finish(told) })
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

  finish(told) {
    this.kit = null;
    look();
    if (told) tell(t('kit.done'));
    else tell(t('kit.untold'), { level: 'warn', hint: t('kit.untold.hint') });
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
