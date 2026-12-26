// Chats: search, read, go on with one in another agent, move to another area, erase.

import { call } from '../bridge.js';
import { offerText } from '../lib/copy.js';
import { askFirst } from '../lib/dialog.js';
import { h } from '../lib/dom.js';
import { Lines } from '../lib/lines.js';
import { act } from '../lib/live.js';
import { tell } from '../lib/news.js';
import { goInstead, justArrived, linkTo } from '../lib/router.js';
import { head, loadPages, Screen, split, splitScreen } from '../lib/screen.js';
import { clock, span, t, visible } from '../lib/text.js';
import { say, theirs, withBoxes } from '../lib/theirs.js';
import { button, Field, Fold, icon, linkButton, note, nothing, since } from '../lib/ui.js';
import { areaName, movedTo } from '../lib/words.js';
import { askForArea } from './move.js';

const PAGE = 40;
const MESSAGES = 50;
const WAIT_FOR_TYPING = 200;

// What was searched for stays while the app is open.
const wanted = { query: '', area: '', agent: '' };

export class Chats extends Screen {
  pages = 1;
  areas = this.ask(() => call('areas.list'));
  agents = this.ask(() => call('agents.list'));
  list = this.ask(() => {
    const question = {};
    if (wanted.query.trim()) question.query = wanted.query.trim();
    if (wanted.area) question.area = wanted.area;
    if (wanted.agent) question.agent = wanted.agent;
    return loadPages('chats.list', 'chats', question, this.pages, PAGE);
  });

  look(changes) {
    Object.assign(wanted, changes);
    this.pages = 1;
    clearTimeout(this.typing);
    this.typing = setTimeout(() => this.list.load(), 'query' in changes ? WAIT_FOR_TYPING : 0);
    this.update();
  }

  view({ id }) {
    const areas = this.areas.data?.areas ?? [];
    if (id) this.lastOpen = id;
    this.goesBackTo = !id && this.list.data?.chats.some((chat) => chat.id === this.lastOpen) ? this.lastOpen : null;
    return h(
      'div',
      splitScreen(id),
      head(t('chats.title'), { focus: !id && !this.goesBackTo }),
      split({
        open: id,
        back: linkTo('chats'),
        list: this.list.show((data) => this.results(data, areas, id)),
        detail: id ? h(Chat, { key: id, id, areas, leave: () => this.leaveGone() }) : h('div', { class: 'detail-empty' }, h('p', null, t('chats.choose'))),
      }),
    );
  }

  /** What was open is gone. The list can still have its row for a moment, but that must not get the focus. */
  leaveGone() {
    this.lastOpen = null;
    goInstead('chats');
  }

  results({ chats, total }, areas, id) {
    const isFiltered = Boolean(wanted.query.trim() || wanted.area || wanted.agent);
    const keepsNone = areas.length > 0 && areas.every((area) => area.chats === 'nothing');
    const rest = total - chats.length;
    if (chats.length === 0 && !isFiltered) {
      return nothing(
        t('chats.none'),
        t(keepsNone ? 'chats.none.off' : 'chats.none.text'),
        keepsNone ? linkButton(t('chats.none.areas'), linkTo('areas'), { kind: 'main' }) : this.older(),
      );
    }
    return [
      this.search(areas),
      h('p', { class: 'list-head', role: 'status' }, isFiltered ? t('chats.found', { n: total }) : t('chats.count', { n: total })),
      chats.length === 0
        ? nothing(t('memory.found.none'), t('memory.found.none.text'), button(t('memory.found.all'), () => this.look({ query: '', area: '', agent: '' })))
        : h('ul', { class: 'rows', role: 'list' }, chats.map((chat) => this.row(chat, areas, id))),
      h(
        'div',
        { class: 'list-foot' },
        rest > 0 &&
          button(t('list.more', { n: rest }), async () => {
            this.pages += 1;
            await this.list.load();
          }),
        this.older(),
      ),
    ];
  }

  older() {
    return button(
      t('chats.older'),
      async () => {
        const { added } = await act('chats.bring_in', {});
        tell(t('chats.older.done', { n: added }));
        await this.list.load();
      },
      { kind: 'quiet', sign: 'clock' },
    );
  }

  search(areas) {
    return h(
      'form',
      { class: 'search', role: 'search', onsubmit: () => this.look({}) },
      h(
        'div',
        { class: 'search-field' },
        icon('search'),
        h('input', {
          type: 'search',
          'aria-label': t('chats.search'),
          placeholder: t('chats.search'),
          autocomplete: 'off',
          dir: 'auto',
          value: wanted.query,
          oninput: (event) => this.look({ query: event.target.value }),
        }),
      ),
      h(
        'div',
        { class: 'filters' },
        h(Field, {
          label: t('memory.area'),
          tag: 'select',
          value: wanted.area,
          options: [{ value: '', label: t('memory.area.all') }, ...areas.map((area) => ({ value: area.id, label: visible(area.title) }))],
          onchange: (event) => this.look({ area: event.target.value }),
        }),
        h(Field, {
          label: t('chats.agent'),
          tag: 'select',
          value: wanted.agent,
          options: [{ value: '', label: t('chats.agent.all') }, ...(this.agents.data?.agents ?? []).map((agent) => ({ value: agent.id, label: visible(agent.name) }))],
          onchange: (event) => this.look({ agent: event.target.value }),
        }),
      ),
    );
  }

  row(chat, areas, openId) {
    const isOpen = chat.id === openId;
    return h(
      'li',
      { key: chat.id, class: `row ${isOpen ? 'is-open' : ''}` },
      h(
        'a',
        { class: 'row-title', href: linkTo('chats', chat.id), 'aria-current': isOpen ? 'true' : null, focus: this.goesBackTo === chat.id && justArrived() },
        theirs(chat.title || t('no_title'), 'span'),
      ),
      chat.hit && h('p', { class: 'row-preview', dir: 'auto' }, marked(chat.hit, wanted.query.trim())),
      h('p', { class: 'meta' }, theirs(chat.agent_name), areaName(areas, chat.area), lastTime(chat) !== null && since(lastTime(chat))),
    );
  }
}

const lastTime = (chat) => chat.ended ?? chat.started;

/** The text with the searched words marked, as children for h(). */
function marked(text, query) {
  if (!query) return withBoxes(text);
  const words = new RegExp(`(${query.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')})`, 'giu');
  return text.split(words).map((part, index) => (index % 2 === 1 ? h('mark', null, withBoxes(part)) : withBoxes(part)));
}

class Chat extends Screen {
  pages = 1;
  one = this.ask(() => loadPages('chats.get', 'messages', { id: this.props.id }, this.pages, MESSAGES));

  view({ areas }) {
    return h('section', { class: 'detail' }, this.one.show((data) => this.read(data, areas)));
  }

  read({ chat, messages, total }, areas) {
    const rest = total - messages.length;
    return [
      h('div', { class: 'detail-kind' }, h('span', { class: 'kind' }, icon('agents'), theirs(chat.agent_name)), areaName(areas, chat.area)),
      h('h2', { tabindex: -1, focus: justArrived() }, theirs(chat.title || t('no_title'), 'span')),
      h(
        'p',
        { class: 'meta' },
        // Some agents keep no times, or only one of them.
        lastTime(chat) !== null && h('span', null, span(chat.started ?? chat.ended, lastTime(chat))),
        h('span', null, say('chats.on', { computer: chat.computer })),
        chat.folder !== null && theirs(chat.folder, 'span', { class: 'path' }),
      ),
      h(
        'div',
        { class: 'actions' },
        button(t('chats.continue'), () => this.goOn(chat), { kind: 'main', sign: 'forward' }),
        areas.length > 1 && button(t('move'), () => this.move(chat, areas), { sign: 'move' }),
        button(t('chats.erase'), () => this.erase(chat), { sign: 'erase' }),
      ),
      chat.only_summary && note('info', t('chats.summary'), t('chats.summary.hint')),
      h('ol', { class: 'messages', role: 'list' }, messages.map((message, index) => this.message(message, index, chat))),
      rest > 0 &&
        button(t('list.more', { n: rest }), async () => {
          this.pages += 1;
          await this.one.load();
        }),
    ];
  }

  message({ role, text, at, tool }, index, chat) {
    const time = at !== null && h('time', { class: 'quiet' }, clock(at));
    if (role === 'tool') {
      return h(
        'li',
        { key: index, class: 'message tool' },
        h(Fold, {
          sign: 'tool',
          label: [tool ? theirs(tool) : t('chats.tool'), ' ', time],
          inside: () => h(Lines, { text, className: 'mono page' }),
        }),
      );
    }
    return h(
      'li',
      { key: index, class: `message ${role}` },
      h('p', { class: 'message-who' }, h('strong', null, role === 'person' ? t('chats.you') : theirs(chat.agent_name)), ' ', time),
      h(Lines, { text }),
    );
  }

  async goOn({ id }) {
    const { text } = await call('chats.continue', { id });
    await offerText({ title: t('chats.continue'), intro: t('chats.continue.text'), text });
  }

  async move({ id, title, area: before }, areas) {
    const ids = [id];
    const area = await askForArea({ areas, now: before, title: t('chats.move'), text: t('chats.move.text') });
    if (!area) return;
    await act('chats.move', { ids, area });
    tell(movedTo(areas, area, title), { undo: () => act('chats.move', { ids, area: before }) });
    await this.one.load();
  }

  async erase({ id, title }) {
    const isErased = await askFirst({
      title: t('chats.erase.title'),
      text: [say('chats.erase.text', { title }), t('erase.no_undo')],
      yes: t('erase.yes'),
      danger: true,
      act: () => act('chats.erase', { id }),
    });
    if (!isErased) return;
    this.props.leave();
    tell(t('chats.erase.done'));
  }
}
