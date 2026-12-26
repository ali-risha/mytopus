// Waiting for your OK: one proposal after the other, with what would change and why it waits. Also the things that were
// changed in two places at the same time, where the person chooses.

import { call } from '../bridge.js';
import { askFirst } from '../lib/dialog.js';
import { h, Part } from '../lib/dom.js';
import { Changes, isLong, Lines } from '../lib/lines.js';
import { act } from '../lib/live.js';
import { tell } from '../lib/news.js';
import { goInstead, justArrived, linkTo } from '../lib/router.js';
import { head, Screen, split, splitScreen } from '../lib/screen.js';
import { t } from '../lib/text.js';
import { askToLeave, keepSafe, TextBox } from '../lib/textbox.js';
import { say, theirs } from '../lib/theirs.js';
import { button, Fold, icon, linkButton, nothing, since, trouble } from '../lib/ui.js';
import { areaName, isArea, isCode, kindTag, whoSaved } from '../lib/words.js';

export class Waiting extends Screen {
  list = this.ask(() => call('waiting.list'));
  areas = this.ask(() => call('areas.list'));

  view({ id }) {
    return h('div', splitScreen(id), head(t('waiting.title'), { focus: !id }), this.list.show((data) => this.all(data, id)));
  }

  all({ items, choices }, id) {
    const entries = [...choices.map((one) => ({ key: one.id, two: true, one })), ...items.map((one) => ({ key: `${one.id} ${one.version}`, two: false, one }))];
    if (entries.length === 0) {
      return nothing(
        t(this.decided ? 'waiting.finished' : 'waiting.none'),
        t('waiting.none.text'),
        linkButton(t('waiting.home'), linkTo('home'), { kind: this.decided ? 'main' : 'plain' }),
        'calm',
      );
    }
    // Without an address, a wide window shows the first one beside the list. A narrow one shows only the list. It stays
    // the same one when others come in, so that nobody says yes to something that has just taken its place.
    const found = id ? entries.findIndex(({ one }) => one.id === id) : Math.max(0, entries.findIndex(({ key }) => key === this.first));
    const open = entries[found];
    if (!id) this.first = open.key;
    return split({
      open: id,
      back: linkTo('waiting'),
      list: [h('p', { class: 'intro' }, t('waiting.intro')), h('ul', { class: 'rows', role: 'list' }, entries.map((entry) => this.row(entry, entry === open)))],
      detail: open
        ? h(open.two ? TwoVersions : Proposal, { key: open.key, one: open.one, areas: this.areas.data?.areas, done: (text) => this.next(entries, found, text) })
        : h('div', { class: 'detail' }, h('p', { tabindex: -1, focus: justArrived() }, t('waiting.gone'))),
    });
  }

  row({ key, two, one }, isOpen) {
    const by = two ? null : one.by;
    return h(
      'li',
      { key, class: `row ${isOpen ? 'is-open' : ''}` },
      h('a', { class: 'row-title', href: linkTo('waiting', one.id), 'aria-current': isOpen ? 'true' : null }, theirs(one.title || t('no_title'), 'span')),
      h('p', { class: 'meta' }, two ? h('span', { class: 'kind' }, icon('versions'), t('waiting.two')) : kindTag(one.kind), by && h('span', null, whoSaved(by)), by && since(one.at)),
    );
  }

  /** Say what was done, and go on with the one that comes after it. */
  async next(entries, index, text) {
    this.decided = true;
    keepSafe(false);
    tell(text);
    const after = entries[index + 1] ?? entries[index - 1];
    await this.list.load();
    if (after) goInstead('waiting', after.one.id);
    else goInstead('waiting');
  }
}

/** What it is and where it belongs. The settings of an area have the area as their title already. */
const kindLine = ({ kind, area }, areas) => h('div', { class: 'detail-kind' }, kindTag(kind), !isArea(kind) && areaName(areas, area));

const TIME_TO_LOOK = 600;

/** Something to decide. For a moment the buttons do nothing, or a double click would also decide the one that comes next. */
class Decision extends Part {
  isReady = false;
  text = null;
  hasStopped = false;
  error = null;

  opened() {
    this.timer = setTimeout(() => {
      this.isReady = true;
      this.update();
    }, TIME_TO_LOOK);
  }

  closed() {
    clearTimeout(this.timer);
  }

  /** Tell the program, then go on. If it does not work, stay here and say why. */
  async decide(method, request, text) {
    try {
      await act(method, request);
    } catch (error) {
      this.error = error;
      this.update();
      return;
    }
    await this.props.done(text);
  }

  /** Close the text field again, but not without a question if something was written. */
  async stopWriting(before) {
    if (this.text !== before && !(await askToLeave())) return;
    keepSafe(false);
    this.text = null;
    this.hasStopped = true;
    this.update();
  }
}

/** One thing that an agent wants to add or change. */
class Proposal extends Decision {
  hasSeenAll = false;

  view({ one, areas }) {
    const isEditing = this.text !== null;
    return h(
      'section',
      { class: 'detail' },
      kindLine(one, areas),
      h('h2', { tabindex: -1, focus: justArrived() }, theirs(one.title || t('no_title'), 'span')),
      h('p', { class: 'meta' }, h('span', null, say('waiting.by', { who: h('span', null, whoSaved(one.by)) })), since(one.at)),
      one.reasons.length > 0 && h('div', { class: 'why' }, h('h3', null, t('waiting.why')), h('ul', { class: 'reasons' }, one.reasons.map((reason, index) => h('li', { key: index }, theirs(reason))))),
      isEditing ? this.edit(one) : this.read(one),
      this.error && trouble(this.error),
      h('div', { class: 'actions decide' }, isEditing ? this.editButtons(one) : this.buttons(one)),
    );
  }

  read(one) {
    return h(
      'div',
      null,
      h('h3', null, t(one.is_new ? 'waiting.is_new' : 'waiting.is_change')),
      h(Changes, {
        diff: one.diff,
        mono: isCode(one.kind),
        onall: () => {
          this.hasSeenAll = true;
        },
      }),
    );
  }

  edit(one) {
    return h(
      'div',
      null,
      one.diff.length > 1 && h('p', { class: 'hint' }, t('waiting.edit.files')),
      h(TextBox, {
        label: t('waiting.edit.label'),
        focus: true,
        initial: one.text,
        rows: 16,
        mono: isCode(one.kind) || one.kind === 'skill',
        changed: (text) => {
          this.text = text;
          keepSafe(text !== one.text);
        },
      }),
    );
  }

  buttons(one) {
    const { id, version, title } = one;
    const disabled = !this.isReady;
    return [
      button(t('waiting.yes'), () => this.approve(one), { kind: 'main', sign: 'check', disabled }),
      // The settings of an area are changed on the page of the area, not as a text.
      !isArea(one.kind) &&
        button(t('waiting.edit'), () => {
          this.text = one.text;
          this.update();
        }, { sign: 'edit', disabled }),
      button(t('waiting.no'), () => this.decide('waiting.reject', { id, version }, say('waiting.no.done', { title })), { sign: 'close', disabled }),
    ];
  }

  editButtons({ id, version, title, text }) {
    return [
      button(t('waiting.edit.yes'), () => this.decide('waiting.approve', { id, version, text: this.text }, say('waiting.yes.done', { title })), { kind: 'main', sign: 'check' }),
      button(t('waiting.edit.back'), () => this.stopWriting(text)),
    ];
  }

  async approve({ id, version, title, diff }) {
    if (!this.hasSeenAll && isLong(diff)) {
      const sure = await askFirst({ title: t('waiting.unseen'), text: [t('waiting.unseen.text')], yes: t('waiting.unseen.yes'), no: t('waiting.unseen.no'), danger: true });
      if (!sure) return;
    }
    await this.decide('waiting.approve', { id, version }, say('waiting.yes.done', { title }));
  }
}

/** Something that was changed in two places at the same time. */
class TwoVersions extends Decision {
  view({ one, areas }) {
    const isWriting = this.text !== null;
    const newest = one.versions.at(-1);
    return h(
      'section',
      { class: 'detail' },
      kindLine(one, areas),
      h('h2', { tabindex: -1, focus: justArrived() }, theirs(one.title || t('no_title'), 'span')),
      h('p', null, t('two.text', { n: one.versions.length })),
      this.error && trouble(this.error),
      isWriting && this.write(one, newest),
      h('div', { class: 'versions' }, one.versions.map((version, index) => this.version(version, one, index, version === newest, isWriting))),
      !isWriting &&
        !isArea(one.kind) &&
        h(
          'div',
          { class: 'actions' },
          button(t('two.write'), () => {
            this.text = newest.text;
            this.update();
          }, { sign: 'edit', focus: this.hasStopped }),
        ),
    );
  }

  version(version, one, index, isNewest, isWriting) {
    const code = isCode(one.kind);
    return h(
      'article',
      { class: 'version-card', key: version.version },
      h('h3', null, t('two.version', { n: index + 1 }), isNewest && h('span', { class: 'flag calm' }, t('two.used'))),
      h('p', { class: 'meta' }, h('span', null, whoSaved(version.by)), since(version.at)),
      h(Lines, { text: version.text, className: code ? 'mono page' : 'page' }),
      h(Fold, { label: t('two.diff'), inside: () => h(Changes, { diff: version.diff, mono: code }) }),
      !isWriting && button(t('two.use'), () => this.choose({ version: version.version }), { sign: 'check', disabled: !this.isReady, 'aria-label': t('two.use.which', { n: index + 1 }) }),
    );
  }

  write(one, newest) {
    return h(
      'div',
      { class: 'write' },
      h(TextBox, {
        label: t('two.write.label'),
        hint: t('two.write.hint'),
        focus: true,
        initial: newest.text,
        rows: 10,
        mono: isCode(one.kind),
        changed: (text) => {
          this.text = text;
          keepSafe(text !== newest.text);
        },
      }),
      h(
        'div',
        { class: 'actions' },
        button(t('two.write.save'), () => this.choose({ text: this.text }), { kind: 'main' }),
        button(t('cancel'), () => this.stopWriting(newest.text)),
      ),
    );
  }

  choose(choice) {
    const { id, title } = this.props.one;
    return this.decide('waiting.choose', { id, ...choice }, say('two.done', { title }));
  }
}
