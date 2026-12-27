// Waiting for your OK: one proposal after the other, with what would change and why it waits. Also the things that were
// changed in two places at the same time, and those that are there twice, where the person chooses.

import { call } from '../bridge.js';
import { askFirst } from '../lib/dialog.js';
import { h, Part } from '../lib/dom.js';
import { Changes, isLong, isNotShown, Lines } from '../lib/lines.js';
import { act } from '../lib/live.js';
import { tell } from '../lib/news.js';
import { goInstead, isGuarded, justArrived, linkTo } from '../lib/router.js';
import { head, Screen, split, splitScreen } from '../lib/screen.js';
import { t } from '../lib/text.js';
import { askToLeave, keepSafe, TextBox } from '../lib/textbox.js';
import { say, theirs } from '../lib/theirs.js';
import { button, decide, Fold, icon, linkButton, newId, note, nothing, since, trouble } from '../lib/ui.js';
import { areaName, fromWhere, isArea, isCode, kindTag, whoSaved } from '../lib/words.js';

export class Waiting extends Screen {
  list = this.ask(() => call('waiting.list'));
  areas = this.ask(() => call('areas.list'));
  /** The address for which something was opened. */
  at = null;
  /**
   * What the person reads, as it was when they opened it. They decide about exactly this, so nothing else takes its
   * place by itself.
   */
  open = null;

  view({ id }) {
    return h('div', splitScreen(id), head(t('waiting.title'), { focus: !id }), this.list.show((data) => this.all(data, id)));
  }

  all({ items, choices, doubles }, id) {
    const entries = [
      ...choices.map((one) => ({ sort: 'two', one })),
      ...items.map((one) => ({ sort: 'proposal', one })),
      ...doubles.map((one) => ({ sort: 'double', one })),
    ];
    if (id !== this.at) {
      this.at = id;
      this.open = null;
    }
    // Without an address, a wide window shows the first one beside the list. A narrow one shows only the list.
    const wanted = this.open?.one.id ?? id;
    const found = wanted ? entries.filter(({ one }) => one.id === wanted) : entries;
    // Several versions of one thing can wait. As long as the open one does, it is this one.
    const now = found.find(({ one }) => one.version === this.open?.one.version) ?? found[0];
    if (now && !this.open) this.show(now);
    const { open } = this;
    if (entries.length === 0 && !open) {
      return nothing(
        t(this.decided ? 'waiting.finished' : 'waiting.none'),
        t('waiting.none.text'),
        linkButton(t('waiting.home'), linkTo('home'), { kind: this.decided ? 'main' : 'plain' }),
        'calm',
      );
    }
    return split({
      open: id,
      back: linkTo('waiting'),
      list:
        entries.length === 0
          ? h('p', { class: 'intro' }, t('waiting.none'))
          : [h('p', { class: 'intro' }, t(items.length > 0 ? 'waiting.intro' : 'waiting.intro.choose')), h('ul', { class: 'rows', role: 'list' }, entries.map((entry) => this.row(entry, entry === now)))],
      detail: open
        ? h(SORTS[open.sort], {
            key: open.key,
            one: open.one,
            start: open.text,
            isAgain: open.isAgain,
            news: this.newsOf(open, now),
            areas: this.areas.data?.areas,
            load: () => this.list.load(),
            deciding: (isDeciding) => {
              open.isDeciding = isDeciding;
            },
            done: (text, more) => this.next(entries, entries.indexOf(now), text, more),
            look: (text) => {
              this.show(now, text, true);
              this.update();
            },
            leave: () => this.goOn(null),
          })
        : h('div', { class: 'detail' }, h('p', { tabindex: -1, focus: justArrived() }, t('waiting.gone'))),
    });
  }

  /** Open something as it is now. `text` is what the person has written for an older version of it. */
  show({ sort, one }, text = null, isAgain = false) {
    this.open = { key: newId(), sort, one, text, isAgain, isDeciding: false };
  }

  /** What has become of the open thing since then: 'newer', 'gone', or null if it is still the same. */
  newsOf(open, now) {
    if (open.isDeciding || open.one === now?.one) return null;
    if (!now) return 'gone';
    if (JSON.stringify(open.one) !== JSON.stringify(now.one)) return 'newer';
    open.one = now.one;
    return null;
  }

  row({ sort, one }, isOpen) {
    const by = sort === 'proposal' ? one.by : null;
    return h(
      'li',
      { key: by ? `${one.id} ${one.version}` : one.id, class: `row ${isOpen ? 'is-open' : ''}` },
      h('a', { class: 'row-title', href: linkTo('waiting', one.id), 'aria-current': isOpen ? 'true' : null }, theirs(one.title || t('no_title'), 'span')),
      h('p', { class: 'meta' }, by ? kindTag(one.kind) : h('span', { class: 'kind' }, icon('versions'), t(sort === 'two' ? 'waiting.two' : 'waiting.double')), by && h('span', null, whoSaved(by)), by && since(one.at)),
    );
  }

  /** Say what was done, and go on with the one that comes after it. */
  async next(entries, index, text, more) {
    const { open } = this;
    this.decided = true;
    keepSafe(false);
    tell(text, more);
    const after = entries[index + 1] ?? entries[index - 1];
    await this.list.load();
    // Unless the person has opened something else by themselves.
    if (this.open === open) this.goOn(after?.one.id ?? null);
  }

  /** Open something else, or another version of the same thing, which has the same address. */
  goOn(id) {
    this.open = null;
    goInstead('waiting', id);
  }
}

/** The name of the main text among the changes. */
const mainFile = (kind) => (kind === 'skill' ? 'SKILL.md' : null);

/** What it is and where it belongs. The settings of an area have the area as their title already. */
const kindLine = ({ kind, area }, areas) => h('div', { class: 'detail-kind' }, kindTag(kind), !isArea(kind) && areaName(areas, area));

/** Something to decide. The next one comes at the same place, so a double click could decide that one too: see decide(). */
class Decision extends Part {
  /** What the person writes, if they do. */
  text = this.props.start;
  /** Whether they wrote it for an older version, so that they have not read this one yet. */
  isUnread = this.props.start !== null;
  hasStopped = false;
  error = null;

  title({ title }) {
    return h('h2', { tabindex: -1, focus: this.props.isAgain || justArrived() }, theirs(title || t('no_title'), 'span'));
  }

  /**
   * What the person can do, below what they read. As soon as there is something newer, they can't decide about the old
   * one any more. But it stays on the screen, and so does what they have written.
   */
  end(buttons) {
    const { news } = this.props;
    return h(
      'div',
      { class: 'decide' },
      h('div', { role: 'status' }, news && this.tellNews(news)),
      this.error && trouble(this.error),
      news ? h('div', { class: 'actions' }, this.newsButton(news)) : buttons.some(Boolean) && h('div', { class: 'actions' }, buttons),
    );
  }

  tellNews(news) {
    const isWriting = this.text !== null;
    if (news === 'gone') return note('info', t('waiting.gone'), isWriting && t('waiting.gone.writing'));
    return note('warn', t('waiting.newer'), t(isWriting ? 'waiting.newer.writing' : 'waiting.newer.reading'));
  }

  newsButton(news) {
    return news === 'gone'
      ? button(t('waiting.gone.next'), () => this.leave(), { kind: 'main' })
      : button(t('waiting.newer.show'), () => this.props.look(this.text), { kind: 'main' });
  }

  /** Tell the program, then go on. If it does not work, stay here and say why. */
  async carryOut(method, request, text, more) {
    const { deciding, done, load } = this.props;
    deciding(true);
    try {
      await act(method, request);
    } catch (error) {
      deciding(false);
      if (error.code === 'changed' || error.code === 'not_found') await load();
      // If somebody else was faster, the page says so by itself now.
      this.error = this.props.news ? null : error;
      this.update();
      return;
    }
    await done(text, more);
  }

  /** Close the text field again, but not without a question if something was written. */
  async stopWriting(before) {
    if (this.text !== before && !(await askToLeave())) return;
    keepSafe(false);
    this.text = null;
    this.isUnread = false;
    this.hasStopped = true;
    this.update();
  }

  /** Go away from something that is decided already. */
  async leave() {
    if (isGuarded() && !(await askToLeave())) return;
    keepSafe(false);
    this.props.leave();
  }
}

/** One thing that an agent wants to add or change. */
class Proposal extends Decision {
  hasSeenAll = false;

  view({ one, areas }) {
    const isEditing = this.text !== null;
    const from = fromWhere(one.source);
    return h(
      'section',
      { class: 'detail' },
      kindLine(one, areas),
      this.title(one),
      h('p', { class: 'meta' }, h('span', null, say('waiting.by', { who: h('span', null, whoSaved(one.by)) })), since(one.at)),
      from && h('p', { class: 'meta' }, h('span', null, from)),
      one.reasons.length > 0 && h('div', { class: 'why' }, h('h3', null, t('waiting.why')), h('ul', { class: 'reasons' }, one.reasons.map((reason, index) => h('li', { key: index }, theirs(reason))))),
      (this.isUnread || !isEditing) && this.read(one),
      isEditing && this.edit(one),
      this.end(isEditing ? this.editButtons(one) : this.buttons(one)),
    );
  }

  read(one) {
    return h(
      'div',
      { key: 'read' },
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
      { key: 'edit' },
      one.diff.length > 1 && h('p', { class: 'hint' }, t('waiting.edit.files')),
      h(TextBox, {
        label: t(this.isUnread ? 'waiting.edit.mine' : 'waiting.edit.label'),
        focus: !this.isUnread,
        initial: this.text,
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
    return [
      decide(t('waiting.yes'), () => this.approve(one, one.diff, {}), { kind: 'main', sign: 'check' }),
      // The settings of an area are changed on the page of the area, not as a text.
      !isArea(one.kind) &&
        decide(t('waiting.edit'), () => {
          this.text = one.text;
          this.update();
        }, { sign: 'edit', focus: this.hasStopped }),
      decide(t('waiting.no'), () => this.carryOut('waiting.reject', { id, version }, say('waiting.no.done', { title })), { sign: 'close' }),
    ];
  }

  editButtons(one) {
    // The main text is the person's own now. The other files come along as they are.
    const others = one.diff.filter(({ file }) => file !== mainFile(one.kind));
    return [
      decide(t('waiting.edit.yes'), () => this.approve(one, others, { text: this.text }), { kind: 'main', sign: 'check' }),
      decide(t('waiting.edit.back'), () => this.stopWriting(one.text)),
    ];
  }

  /** `diff` is what the person has to have seen before. */
  async approve({ id, version, title }, diff, more) {
    const isHidden = diff.some(({ lines }) => isNotShown(lines));
    if (isHidden || (!this.hasSeenAll && isLong(diff))) {
      const sure = await askFirst({
        title: t('waiting.unseen'),
        text: [t(isHidden ? 'waiting.unseen.file' : 'waiting.unseen.text')],
        yes: t('waiting.unseen.yes'),
        no: t(isHidden ? 'back' : 'waiting.unseen.no'),
        danger: true,
      });
      if (!sure) return;
    }
    await this.carryOut('waiting.approve', { id, version, ...more }, say('waiting.yes.done', { title }));
  }
}

/** Something that was changed in two places at the same time. */
class TwoVersions extends Decision {
  view({ one, news, areas }) {
    const isWriting = this.text !== null;
    const newest = one.versions.at(-1);
    return h(
      'section',
      { class: 'detail' },
      kindLine(one, areas),
      this.title(one),
      h('p', null, t('two.text', { n: one.versions.length })),
      h('div', { class: 'versions' }, one.versions.map((version, index) => this.version(version, one, index, version === newest, !isWriting && !news))),
      isWriting && this.write(one, newest),
      this.end(isWriting ? this.writeButtons(newest) : [!isArea(one.kind) && this.writeButton(newest)]),
    );
  }

  version(version, one, index, isNewest, canUse) {
    const code = isCode(one.kind);
    return h(
      'article',
      { class: 'version-card', key: version.version },
      h('h3', null, t('two.version', { n: index + 1 }), isNewest && h('span', { class: 'flag calm' }, t('two.used'))),
      h('p', { class: 'meta' }, h('span', null, whoSaved(version.by)), since(version.at)),
      h(Lines, { text: version.text, className: code ? 'mono page' : 'page' }),
      h(Fold, { label: t('two.diff'), inside: () => h(Changes, { diff: version.diff, mono: code }) }),
      canUse && decide(t('two.use'), () => this.choose({ version: version.version }), { sign: 'check', 'aria-label': t('two.use.which', { n: index + 1 }) }),
    );
  }

  write(one, newest) {
    return h(TextBox, {
      label: t('two.write.label'),
      hint: this.isUnread ? null : t('two.write.hint'),
      focus: !this.isUnread,
      initial: this.text,
      rows: 10,
      mono: isCode(one.kind),
      changed: (text) => {
        this.text = text;
        keepSafe(text !== newest.text);
      },
    });
  }

  writeButton(newest) {
    const write = () => {
      this.text = newest.text;
      this.update();
    };
    return button(t('two.write'), write, { sign: 'edit', focus: this.hasStopped });
  }

  writeButtons(newest) {
    return [
      decide(t('two.write.save'), () => this.choose({ text: this.text }), { kind: 'main' }),
      decide(t('cancel'), () => this.stopWriting(newest.text)),
    ];
  }

  choose(choice) {
    const { id, title } = this.props.one;
    return this.carryOut('waiting.choose', { id, ...choice }, say('two.done', { title }));
  }
}

/** Something that is there more than once with the same words. The person keeps one, like with photos on a phone. */
class Double extends Decision {
  view({ one, news, areas }) {
    const { items, text, kind } = one;
    return h(
      'section',
      { class: 'detail' },
      kindLine(one, areas),
      this.title(one),
      h('p', null, t('double.text', { n: items.length })),
      h('div', { class: 'versions beside' }, items.map((item, index) => this.item(item, index, !news))),
      h('h3', null, t('double.words')),
      h(Lines, { text, className: isCode(kind) ? 'mono page' : 'page' }),
      this.end([decide(t('double.all'), () => this.keepAll())]),
    );
  }

  item({ id, title, by, at }, index, canKeep) {
    return h(
      'article',
      { class: 'version-card', key: id },
      h('h3', null, theirs(title || t('no_title'))),
      h('p', { class: 'meta' }, h('span', null, whoSaved(by)), since(at)),
      canKeep && decide(t('double.keep'), () => this.keep(id, title), { sign: 'check', 'aria-label': t('double.keep.which', { n: index + 1 }) }),
    );
  }

  get ids() {
    return this.props.one.items.map(({ id }) => id);
  }

  keep(id, title) {
    const others = this.ids.filter((other) => other !== id);
    const undo = () => act('items.restore', { ids: others });
    return this.carryOut('waiting.keep', { ids: this.ids, keep: id }, say('double.done', { title }), { undo });
  }

  keepAll() {
    return this.carryOut('waiting.keep', { ids: this.ids }, t('double.all.done'));
  }
}

const SORTS = { two: TwoVersions, proposal: Proposal, double: Double };
