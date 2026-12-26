// Memory: search, read, change, delete, bring back, move and erase what is stored.

import { call } from '../bridge.js';
import { askFirst, tellFirst } from '../lib/dialog.js';
import { h, Part } from '../lib/dom.js';
import { Changes, Lines } from '../lib/lines.js';
import { act } from '../lib/live.js';
import { tell } from '../lib/news.js';
import { go, goInstead, justArrived, linkTo } from '../lib/router.js';
import { head, loadPages, Screen, split, splitScreen } from '../lib/screen.js';
import { fileSize, t, visible } from '../lib/text.js';
import { say, theirs } from '../lib/theirs.js';
import { Answer, button, Field, Fold, icon, linkButton, newId, note, nothing, since } from '../lib/ui.js';
import { areaName, isCode, kindName, kindTag, MEMORY_KINDS, movedManyTo, movedTo, whatHappened, whoSaved } from '../lib/words.js';
import { Editor } from './editor.js';
import { askForArea } from './move.js';

const PAGE = 60;
const VERSIONS = 5;
const WAIT_FOR_TYPING = 200;
const NEW = 'new';

// What was searched for stays while the app is open, also when another screen was opened in between.
const wanted = { query: '', area: '', kind: '', deleted: false };

export class Memory extends Screen {
  pages = 1;
  areas = this.ask(() => call('areas.list'));
  list = this.ask(() => this.loadList());
  /** The ids that are ticked, or null if nothing is being picked. */
  picked = null;

  loadList() {
    const { query, area, kind, deleted } = wanted;
    const question = {};
    if (query.trim()) question.query = query.trim();
    if (area) question.area = area;
    if (kind) question.kind = kind;
    if (deleted) question.deleted = true;
    return loadPages('items.list', 'items', question, this.pages, PAGE);
  }

  look(changes) {
    Object.assign(wanted, changes);
    this.pages = 1;
    this.picked = null;
    clearTimeout(this.typing);
    this.typing = setTimeout(() => this.list.load(), 'query' in changes ? WAIT_FOR_TYPING : 0);
    this.update();
  }

  view({ id }) {
    const areas = this.areas.data?.areas ?? [];
    // Back in the list, the focus goes to the row that was open, if it is still there.
    this.goesBackTo = !id && this.list.data?.items.some((item) => item.id === this.lastOpen) ? this.lastOpen : null;
    return h(
      'div',
      splitScreen(id),
      head(t('memory.title'), {
        focus: !id && !this.goesBackTo,
        action: linkButton(t('memory.new'), linkTo('memory', NEW), { kind: 'main', sign: 'plus' }),
      }),
      split({
        open: id,
        back: linkTo('memory'),
        list: [this.search(areas), this.list.show((data) => this.results(data, areas, id))],
        detail: this.detail(id, areas),
      }),
    );
  }

  detail(id, areas) {
    if (id) this.lastOpen = id;
    if (id === NEW) {
      return h('section', { class: 'detail', key: NEW }, h('h2', { tabindex: -1, focus: justArrived() }, t('memory.new.title')), h(Editor, { areas, area: wanted.area || 'personal', done: (saved) => (saved ? goInstead('memory', saved) : go('memory')) }));
    }
    if (id) return h(Detail, { key: id, id, areas, leave: () => this.leaveGone() });
    return h('div', { class: 'detail-empty' }, h('p', null, t('memory.choose')));
  }

  /** What was open is gone. The list can still have its row for a moment, but that must not get the focus. */
  leaveGone() {
    this.lastOpen = null;
    goInstead('memory');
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
          'aria-label': t('memory.search'),
          placeholder: t('memory.search'),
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
          label: t('memory.kind'),
          tag: 'select',
          value: wanted.kind,
          options: [{ value: '', label: t('memory.kind.all') }, ...MEMORY_KINDS.map((kind) => ({ value: kind, label: kindName(kind) }))],
          onchange: (event) => this.look({ kind: event.target.value }),
        }),
      ),
    );
  }

  results({ items, total }, areas, id) {
    const isFiltered = Boolean(wanted.query.trim() || wanted.area || wanted.kind);
    const rest = total - items.length;
    return [
      wanted.deleted && note('info', t('memory.deleted.title'), t('memory.deleted.text'), button(t('memory.deleted.back'), () => this.look({ deleted: false }))),
      h(
        'div',
        { class: 'list-head' },
        h('p', { role: 'status' }, isFiltered || wanted.deleted ? t('memory.found', { n: total }) : t('memory.count', { n: total })),
        items.length > 1 && !this.picked && button(t('memory.pick'), () => this.startPicking(), { kind: 'quiet' }),
      ),
      this.picked && this.pickBar(items, areas),
      items.length === 0 && this.none(isFiltered),
      items.length > 0 && h('ul', { class: 'rows', role: 'list' }, items.map((item) => this.row(item, areas, id))),
      (rest > 0 || !wanted.deleted) &&
        h(
          'div',
          { class: 'list-foot' },
          rest > 0 &&
            button(t('list.more', { n: rest }), async () => {
              this.pages += 1;
              await this.list.load();
            }),
          !wanted.deleted && button(t('memory.deleted.show'), () => this.look({ deleted: true }), { kind: 'quiet', sign: 'delete' }),
        ),
    ];
  }

  none(isFiltered) {
    if (wanted.deleted) return nothing(t('memory.deleted.none'), null);
    if (isFiltered) {
      return nothing(t('memory.found.none'), t('memory.found.none.text'), button(t('memory.found.all'), () => this.look({ query: '', area: '', kind: '' })));
    }
    return nothing(t('memory.none'), t('memory.none.text'), linkButton(t('memory.none.agents'), linkTo('agents')));
  }

  row(item, areas, openId) {
    const title = theirs(item.title || t('no_title'), 'span');
    return h(
      'li',
      { key: item.id, class: `row ${item.id === openId ? 'is-open' : ''}` },
      this.picked
        ? h('label', { class: 'row-title' }, h('input', { type: 'checkbox', checked: this.picked.has(item.id), onchange: () => this.pick(item.id) }), title)
        : h('a', { class: 'row-title', href: linkTo('memory', item.id), 'aria-current': item.id === openId ? 'true' : null, focus: this.goesBackTo === item.id && justArrived() }, title),
      item.preview && theirs(item.preview, 'p', { class: 'row-preview' }),
      h(
        'p',
        { class: 'meta' },
        kindTag(item.kind),
        areaName(areas, item.area),
        since(item.at),
        item.waiting && h('span', { class: 'flag' }, t('flag.waiting')),
        item.conflict && h('span', { class: 'flag' }, t('flag.two')),
      ),
    );
  }

  // ---- several at once ----

  startPicking() {
    this.picked = new Set();
    this.update();
  }

  pick(id) {
    if (!this.picked.delete(id)) this.picked.add(id);
    this.update();
  }

  pickBar(items, areas) {
    const ids = items.map((item) => item.id).filter((id) => this.picked.has(id));
    const none = ids.length === 0;
    return h(
      'div',
      { class: 'pick-bar' },
      h('p', { role: 'status' }, t('memory.picked', { n: ids.length })),
      button(t('memory.pick.all'), () => {
        this.picked = new Set(items.map((item) => item.id));
        this.update();
      }, { kind: 'quiet' }),
      wanted.deleted
        ? button(t('restore'), () => this.restore(ids), { disabled: none, sign: 'undo' })
        : [
            button(t('move'), () => this.move(ids, areas), { disabled: none, sign: 'move' }),
            button(t('delete'), () => this.delete(ids), { disabled: none, sign: 'delete' }),
          ],
      button(t('cancel'), () => {
        this.picked = null;
        this.update();
      }, { kind: 'quiet' }),
    );
  }

  async delete(ids) {
    await act('items.delete', { ids });
    this.picked = null;
    tell(t('memory.deleted.done', { n: ids.length }), { undo: () => act('items.restore', { ids }) });
    await this.list.load();
  }

  async restore(ids) {
    await act('items.restore', { ids });
    this.picked = null;
    tell(t('memory.restored.done', { n: ids.length }));
    await this.list.load();
  }

  async move(ids, areas) {
    const area = await askForArea({ areas, title: t('move.title', { n: ids.length }), text: t('move.text') });
    if (!area) return;
    await act('items.move', { ids, area });
    this.picked = null;
    tell(movedManyTo(areas, area, ids.length));
    await this.list.load();
  }
}

/** Everything about one thing. */
class Detail extends Screen {
  one = this.ask(() => call('items.get', { id: this.props.id }));
  versions = VERSIONS;
  isEditing = false;
  /** After that, the focus goes back to the title. */
  wasEditing = false;

  view({ areas }) {
    return h(
      'section',
      { class: 'detail' },
      this.one.show((data) => (this.isEditing ? this.edit(data, areas) : this.read(data, areas))),
    );
  }

  edit(data, areas) {
    return [
      h('h2', { tabindex: -1, key: 'edit', focus: true }, t('memory.edit.title')),
      h(Editor, {
        areas,
        one: data,
        done: async (saved) => {
          this.isEditing = false;
          this.wasEditing = true;
          if (saved) await this.one.load();
          this.update();
        },
      }),
    ];
  }

  read(data, areas) {
    const { item, text, files, fields } = data;
    const others = Object.entries(fields);
    return [
      h('div', { class: 'detail-kind' }, kindTag(item.kind), areaName(areas, item.area)),
      h('h2', { tabindex: -1, key: 'read', focus: justArrived() || this.wasEditing }, theirs(item.title || t('no_title'), 'span')),
      h('p', { class: 'meta' }, h('span', null, whoSaved(item.by)), since(item.at)),
      item.tags.length > 0 && h('ul', { class: 'tags', role: 'list', 'aria-label': t('memory.tags') }, item.tags.map((tag, index) => h('li', { key: index }, theirs(tag)))),
      item.deleted && note('info', t('memory.is_deleted'), t('memory.is_deleted.text'), button(t('restore'), () => this.restore(item), { kind: 'main', sign: 'undo' })),
      item.waiting && note('info', t('memory.is_waiting'), null, linkButton(t('memory.is_waiting.open'), linkTo('waiting', item.id))),
      item.conflict && note('warn', t('memory.is_two'), t('memory.is_two.text'), linkButton(t('memory.is_two.open'), linkTo('waiting', item.id))),
      text ? h(Lines, { key: `text-${data.heads.join()}`, text, className: isCode(item.kind) ? 'mono page' : 'page' }) : h('p', { class: 'quiet' }, t('memory.no_text')),
      !item.deleted &&
        h(
          'div',
          { class: 'actions' },
          button(t('edit'), () => {
            this.isEditing = true;
            this.update();
          }, { sign: 'edit' }),
          button(t('delete'), () => this.delete(item), { sign: 'delete' }),
        ),
      files.length > 0 && h('section', null, h('h3', null, t('memory.files', { n: files.length })), files.map((file) => this.file(file))),
      this.history(data),
      h(Fold, { label: t('more'), inside: () => this.more(item, areas, others) }),
    ];
  }

  file({ path, size, text }) {
    return h(Fold, {
      key: path,
      sign: 'agent-file',
      label: [theirs(path), ' ', h('span', { class: 'quiet' }, fileSize(size))],
      inside: () => (text === null ? h('p', { class: 'quiet' }, t('memory.file.unreadable')) : h(Lines, { text, className: 'mono page' })),
    });
  }

  history({ item, files, versions, heads }) {
    const sorted = [...versions].sort((a, b) => b.at - a.at);
    const rest = sorted.length - this.versions;
    return h(
      'section',
      { class: 'history' },
      h('h3', null, t('memory.history')),
      h(
        'ol',
        { role: 'list' },
        sorted.slice(0, this.versions).map((version) => h(Version, { key: version.version, version, item, heads, hasFiles: files.length > 0, changed: () => this.one.load() })),
      ),
      rest > 0 &&
        button(t('memory.history.more', { n: rest }), () => {
          this.versions += 50;
          this.update();
        }, { kind: 'quiet' }),
    );
  }

  more(item, areas, others) {
    return [
      others.length > 0 && h('dl', { class: 'facts' }, others.map(([name, value]) => h('div', { key: name }, h('dt', null, theirs(name)), h('dd', null, theirs(value))))),
      h(
        'div',
        { class: 'actions' },
        !item.deleted && areas.length > 1 && button(t('move.open'), () => this.move(item, areas), { sign: 'move' }),
        button(t('erase.open'), () => this.erase(item), { kind: 'danger', sign: 'erase' }),
      ),
      h('p', { class: 'hint' }, t('erase.hint')),
    ];
  }

  async delete(item) {
    const ids = [item.id];
    await act('items.delete', { ids });
    tell(say('deleted', { title: item.title }), { undo: () => act('items.restore', { ids }) });
    this.props.leave();
  }

  async restore(item) {
    await act('items.restore', { ids: [item.id] });
    tell(say('memory.restored.one', { title: item.title }));
    await this.one.load();
  }

  async move(item, areas) {
    const ids = [item.id];
    const area = await askForArea({ areas, now: item.area, title: t('move.title', { n: 1 }), text: t('move.text') });
    if (!area) return;
    await act('items.move', { ids, area });
    tell(movedTo(areas, area, item.title), { undo: () => act('items.move', { ids, area: item.area }) });
    await this.one.load();
  }

  async erase(item) {
    const answer = await askFirst({
      title: t('erase.title'),
      text: [say('erase.text', { title: item.title }), t('erase.text.more')],
      yes: t('erase.yes'),
      danger: true,
      act: () => act('items.erase', { id: item.id }),
    });
    if (!answer) return;
    this.props.leave();
    if (answer.still_seen.length === 0) {
      tell(t('erase.done'));
      return;
    }
    await tellFirst({
      title: t('erase.done'),
      inside: [
        h('p', null, t('erase.still')),
        h('ul', { class: 'reasons' }, answer.still_seen.map((copy, index) => h('li', { key: index }, h('strong', null, theirs(copy.agent_name)), h('br'), theirs(copy.path, 'span', { class: 'path' })))),
      ],
    });
  }
}

/** One entry in the history, with what it changed. */
class Version extends Part {
  id = newId();
  data = new Answer(this, () => call('items.version', { id: this.props.item.id, version: this.props.version.version }));

  view({ version, item, hasFiles }) {
    return h(
      'li',
      { class: 'version' },
      h(
        'p',
        { class: 'meta' },
        h('strong', { id: this.id }, whatHappened(version.what)),
        h('span', null, whoSaved(version.by)),
        since(version.at),
        version.current && h('span', { class: 'flag calm' }, t('memory.history.now')),
        version.waiting && h('span', { class: 'flag' }, t('flag.waiting')),
        version.rejected && h('span', { class: 'flag calm' }, t('memory.history.rejected')),
      ),
      h(Fold, {
        label: t('memory.history.show'),
        onopen: () => this.data.load(),
        inside: () => h('div', null, this.data.show((data) => this.changes(data, version, item, hasFiles))),
      }),
    );
  }

  changes(data, version, item, hasFiles) {
    // The answer has only the main text of a version. With further files, going back would mix old and new.
    const canUse = !version.current && !version.waiting && !item.deleted && !hasFiles && version.what !== 'deleted';
    return [
      data.title !== item.title && h('p', null, say('memory.history.title', { title: data.title })),
      h(Changes, { diff: data.diff, mono: isCode(item.kind) }),
      canUse && button(t('memory.history.use'), () => this.use(data, item), { sign: 'undo' }),
    ];
  }

  /** The older version takes the place of what the person sees now, and of nothing newer. */
  async use({ title, text }, item) {
    const { heads, changed } = this.props;
    try {
      await act('items.save', { id: item.id, kind: item.kind, area: item.area, title, text, tags: item.tags, heads });
      tell(t('memory.history.used'));
    } catch (error) {
      if (error.code !== 'changed') throw error;
      tell(t('memory.history.changed'), { level: 'warn' });
    }
    await changed();
  }
}
