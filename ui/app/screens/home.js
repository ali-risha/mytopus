// Home: is everything fine, what waits for an OK, who works on what, and what was saved lately.

import { call } from '../bridge.js';
import { askFirst, tellFirst } from '../lib/dialog.js';
import { h, Part } from '../lib/dom.js';
import { begin } from '../lib/flow.js';
import { act, live } from '../lib/live.js';
import { tell } from '../lib/news.js';
import { justArrived, linkTo } from '../lib/router.js';
import { Screen } from '../lib/screen.js';
import { clock, span, t } from '../lib/text.js';
import { say, theirs } from '../lib/theirs.js';
import { button, decide, drawing, icon, linkButton, note, programNote, since } from '../lib/ui.js';
import { areaName, isArea, kindName, kindTag, whatHappened, whoSaved } from '../lib/words.js';

const GROUPS = 6;
const SHOWN_CHANGES = 5;
const MORE_CHANGES = 50;
const SHOWN_WAITING = 3;
// What the id of a notice starts with. These say that something happened which only the person may do.
const WAS_THAT_YOU = /^(?:computer|removed|kit):/;
// Notices about one computer or kit have its name in their id, the others are about several of them.
// This one was perhaps added by somebody else.
const ADDED = /^computer:(.+)$/;
// These can mean that this computer has to be set up again. Then the program says so too.
const SET_UP_AGAIN = /^(?:twice:|no-key$)/;
const ABOUT_COMPUTERS = /^(?:(?:computer|removed|kit|twice|withdrawn):|(?:computers|removed|kits|contested|no-kit|full)$)/;

export class Home extends Screen {
  pages = 1;
  activity = this.ask(() => this.loadActivity());
  waiting = this.ask(() => call('waiting.list'));
  tasks = this.ask(() => call('tasks.list'));
  areas = this.ask(() => call('areas.list'));

  async loadActivity() {
    const groups = new Map();
    let before;
    let more = true;
    for (let page = 0; page < this.pages && more; page += 1) {
      const answer = await call('activity.list', before === undefined ? { limit: GROUPS } : { limit: GROUPS, before });
      for (const group of answer.groups) {
        const known = groups.get(group.key);
        if (known) known.changes.push(...group.changes);
        else groups.set(group.key, group);
      }
      const oldest = Math.min(...answer.groups.map((group) => group.from));
      more = answer.more && oldest !== before;
      before = oldest;
    }
    return { groups: [...groups.values()], more };
  }

  view() {
    const working = this.tasks.data?.tasks.filter((task) => task.state === 'claimed') ?? [];
    return h(
      'div',
      { class: 'screen home' },
      h(Weather),
      h(
        'div',
        { class: 'home-columns' },
        h('div', { class: 'home-main' }, this.waiting.show((data) => this.waitingBox(data)), h('section', { class: 'lately' }, h('h2', null, t('home.lately')), this.activity.show((data) => this.lately(data)))),
        this.tasks.data &&
          h(
            'section',
            { class: 'home-side' },
            h('h2', null, t('home.working')),
            working.length === 0 ? h('p', { class: 'quiet' }, t('home.working.none')) : h('ul', { class: 'working', role: 'list' }, working.slice(0, 6).map((task) => this.task(task))),
            h('p', null, h('a', { href: linkTo('tasks') }, t('home.tasks'))),
          ),
      ),
    );
  }

  waitingBox({ items, choices, doubles }) {
    const all = [...choices.map((one) => ({ ...one, sort: 'two' })), ...items, ...doubles.map((one) => ({ ...one, sort: 'double' }))];
    const count = all.length;
    if (count === 0) return null;
    return h(
      'section',
      { class: 'waiting-box' },
      h('h2', null, t('waiting.title')),
      h(
        'ul',
        { role: 'list' },
        all.slice(0, SHOWN_WAITING).map((one) =>
          h(
            'li',
            { key: one.version ?? one.id },
            h('a', { href: linkTo('waiting', one.id) }, theirs(one.title || t('no_title'))),
            h('p', { class: 'meta' }, one.sort ? h('span', { class: 'kind' }, icon('versions'), t(one.sort === 'two' ? 'waiting.two' : 'waiting.double')) : kindTag(one.kind), !one.sort && h('span', null, whoSaved(one.by))),
          ),
        ),
      ),
      // Only one main button: the recovery kit comes first.
      linkButton(t('home.waiting.open', { n: count }), linkTo('waiting'), { kind: live.state.kit_saved ? 'main' : 'plain' }),
    );
  }

  task(task) {
    const agent = task.agent_name ?? t('who.some_agent');
    return h(
      'li',
      { key: task.id },
      h('a', { href: linkTo('tasks') }, theirs(task.title)),
      h('p', { class: 'hint' }, task.until ? say('task.working_until', { agent, time: clock(task.until) }) : say('task.working', { agent })),
    );
  }

  lately({ groups, more }) {
    if (groups.length === 0) return h('p', { class: 'quiet' }, t('home.lately.none'));
    return [
      groups.map((group) => h(Group, { key: group.key, group, areas: this.areas.data?.areas, changed: () => this.activity.load() })),
      more &&
        button(t('home.lately.more'), async () => {
          this.pages += 1;
          await this.activity.load();
        }),
    ];
  }
}

/** The state of everything in one picture and one sentence. */
class Weather extends Part {
  view() {
    const { state } = live;
    const { copy, notices, kit_saved: kitSaved, waiting } = state;
    const bad = copy.problem || notices.some((notice) => notice.level === 'problem');
    // The others that can't be closed stay for weeks, for example a file that can't be taken in.
    const isNews = ({ id, level, can_close: canClose }) => level === 'warn' && (canClose || ABOUT_COMPUTERS.test(id));
    const unseen = notices.filter(isNews).length;
    const [art, title] = bad
      ? ['worried', t('home.trouble')]
      : !kitSaved
        ? ['asking', t('home.unfinished')]
        : unseen > 0
          ? ['asking', t('home.look', { n: unseen })]
          : waiting > 0
            ? ['asking', t('home.asking', { n: waiting })]
            : ['calm', t('home.fine')];
    return h(
      'section',
      null,
      h(
        'div',
        { class: 'weather' },
        h(
          'div',
          { class: 'weather-text' },
          h('h1', { tabindex: -1, focus: justArrived() }, title),
          h('p', null, this.copy(copy)),
          !copy.on && h('div', { class: 'actions' }, linkButton(t('home.choose_place'), linkTo('settings'))),
        ),
        drawing(art, 'weather-art'),
        h('div', { class: 'weather-sea', 'aria-hidden': 'true' }),
      ),
      (copy.problem || !kitSaved || notices.length > 0) &&
        h(
          'div',
          { class: 'weather-notes' },
          !kitSaved && note('warn', t('home.kit'), t('home.kit.hint'), linkButton(t('home.kit.open'), linkTo('computers', 'kit'), { kind: 'main', sign: 'kit' })),
          copy.problem && programNote('problem', copy.problem, [button(t('again'), () => act('copy.now')), linkButton(t('home.copy_settings'), linkTo('settings'))]),
          notices.map((notice, index) => this.notice(notice, `notice-${index}`)),
        ),
    );
  }

  /** With buttons it is a group with a name, so that a screen reader says what each of them is about. */
  notice(notice, labelId) {
    const { id, level, message, hint, can_close: canClose } = notice;
    const actions = [
      canClose && decide(t(WAS_THAT_YOU.test(id) ? 'home.notice.me' : 'home.notice.seen'), () => act('notices.close', { id })),
      ADDED.test(id) && linkButton(t('home.notice.not_me'), linkTo('computers', ADDED.exec(id)[1])),
      SET_UP_AGAIN.test(id) && live.state.again && button(t('stopped.again'), () => begin('again')),
      ABOUT_COMPUTERS.test(id) && linkButton(t('home.computers'), linkTo('computers')),
    ].filter(Boolean);
    if (actions.length === 0) return h('div', { key: id }, programNote(level, notice));
    const words = h('span', { id: labelId }, theirs(message));
    return h('div', { key: id, role: 'group', 'aria-labelledby': labelId }, note(level, words, hint && theirs(hint), actions));
  }

  copy({ on, busy, last, label, problem }) {
    if (!on) return t('home.copy.none');
    if (busy) return say('home.copy.busy', { place: label ?? t('copy.place') });
    if (problem) return last ? say('home.copy.old', { place: label ?? t('copy.place'), ago: since(last) }) : t('home.copy.never');
    return last ? say('home.copy.fine', { place: label ?? t('copy.place'), ago: since(last) }) : say('home.copy.first', { place: label ?? t('copy.place') });
  }
}

/** What one agent, one person or one import saved in one go. */
class Group extends Part {
  shown = SHOWN_CHANGES;

  view({ group, areas }) {
    const { by, changes } = group;
    const open = changes.filter((change) => change.can_undo).length;
    const rest = changes.length - this.shown;
    return h(
      'article',
      { class: 'group' },
      h('header', null, icon(by.who === 'agent' || by.who === 'import' ? 'agents' : 'person'), h('h3', null, whoSaved(by)), h('p', { class: 'meta' }, span(group.from, group.to))),
      h('ul', { role: 'list' }, changes.slice(0, this.shown).map((change) => this.change(change, areas))),
      h(
        'div',
        { class: 'group-foot' },
        rest > 0 &&
          button(t('list.more', { n: rest }), () => {
            this.shown += MORE_CHANGES;
            this.update();
          }, { kind: 'quiet' }),
        by.agent && by.session && open > 1 && button(t('home.undo_chat', { n: open }), () => this.undoChat(by, open), { kind: 'quiet', sign: 'undo' }),
      ),
    );
  }

  change(change, areas) {
    return h(
      'li',
      { key: change.version, class: change.what === 'deleted' ? 'was-deleted' : '' },
      h(
        'div',
        null,
        h('a', { href: isArea(change.kind) ? linkTo('areas', change.area) : linkTo('memory', change.id) }, theirs(change.title || t('no_title'))),
        h('p', { class: 'meta' }, h('span', null, whatHappened(change.what)), h('span', null, kindName(change.kind)), !isArea(change.kind) && areaName(areas, change.area)),
      ),
      change.can_undo &&
        button(t('undo'), async () => {
          await act('activity.undo', { id: change.id, version: change.version });
          tell(say('home.undone', { title: change.title }));
          await this.props.changed();
        }, { kind: 'quiet', sign: 'undo', 'aria-label': t('home.undo_one', { title: change.title }) }),
    );
  }

  async undoChat(by, count) {
    const answer = await askFirst({
      title: t('home.undo_chat.title'),
      text: [say('home.undo_chat.text', { n: count, agent: by.agent_name ?? by.agent })],
      yes: t('home.undo_chat.yes'),
      act: () => act('activity.undo_chat', { agent: by.agent, session: by.session }),
    });
    if (!answer) return;
    await this.props.changed();
    tell(t('home.undo_chat.done', { n: answer.undone }));
    if (answer.left.length > 0) {
      await tellFirst({
        title: t('home.undo_chat.left'),
        inside: [
          h('p', null, t('home.undo_chat.left.text')),
          h('ul', { class: 'reasons' }, answer.left.map((one) => h('li', { key: one.id }, h('strong', null, theirs(one.title)), ' ', theirs(one.why)))),
        ],
      });
    }
  }
}
