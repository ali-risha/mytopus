// Shows long texts and differences, line by line, so that nothing in them can hide.
//
// Tricks this has to stop: characters nobody can see (shown as boxes), the bad part thousands of empty lines further
// down (they are put together), or far to the side (lines are broken), or at the end of a very long text (the screen
// always says how much is not shown yet).

import { h, Part } from './dom.js';
import { countHidden } from './hidden.js';
import { fileSize, startOf, t } from './text.js';
import { theirs } from './theirs.js';
import { button, icon, note } from './ui.js';

const FIRST = 200;
const NEXT = 1000;
const LONG_LINE = 2000;
const EMPTY_LINES = 4;
const FIRST_FILES = 20;

/** What the program says instead of a file that is too long, or not a text. */
const NOT_SHOWN = /^\((\d+) bytes, can't be shown\)$/;

const asLines = (text) => text.split('\n').map((s) => ({ t: ' ', s }));

/** Put many empty lines, one after the other, together to one entry. */
function rowsOf(lines) {
  const rows = [];
  let empty = [];
  const flush = () => {
    if (empty.length > EMPTY_LINES) rows.push({ t: empty[0].t, gap: empty.length });
    else rows.push(...empty);
    empty = [];
  };
  for (const line of lines) {
    if (line.t !== '…' && line.s.trim() === '' && countHidden(line.s) === 0) {
      if (empty.length && empty[0].t !== line.t) flush();
      empty.push(line);
    } else {
      flush();
      rows.push(line);
    }
  }
  flush();
  return rows;
}

/** Whether a line is so long that only its start is shown at first. */
const isWide = (row) => !row.gap && row.t !== '…' && row.s.length > LONG_LINE;
const isShort = (rows) => rows.length <= FIRST && !rows.some(isWide);

const SAME = ['same', '', null];
const SIGNS = new Map([
  ['+', ['add', '+', 'lines.new']],
  ['-', ['gone', '−', 'lines.gone']],
  ['…', ['same-rest', '', null]],
]);

/** One text or the changes in one file. `onall` is called when the person has opened everything that was left out. */
export class Lines extends Part {
  shown = FIRST;
  open = new Set();

  view({ text, lines, className = '' }) {
    if (this.from !== (lines ?? text)) {
      this.from = lines ?? text;
      this.rows = rowsOf(lines ?? asLines(text));
    }
    const rest = this.rows.length - this.shown;
    return h(
      'div',
      { class: `lines ${lines ? 'has-signs' : ''} ${className}` },
      h('ol', { role: 'list' }, this.rows.slice(0, this.shown).map((row, index) => this.line(row, index, Boolean(lines)))),
      rest > 0 &&
        h(
          'div',
          { class: 'lines-rest' },
          h('p', null, icon('warn'), t('lines.rest', { n: rest })),
          rest > NEXT && button(t('lines.next', { n: NEXT }), () => this.more(NEXT), { kind: 'plain' }),
          button(t('lines.all'), () => this.more(rest), { kind: 'plain' }),
        ),
    );
  }

  more(count) {
    this.shown += count;
    this.reveal();
  }

  reveal() {
    this.update();
    const isAll = this.shown >= this.rows.length && this.rows.every((row, index) => !isWide(row) || this.open.has(index));
    if (isAll) this.props.onall?.();
  }

  line(row, index, hasSigns) {
    const [name, sign, words] = SIGNS.get(row.t) ?? SAME;
    if (row.gap) {
      return h('li', { class: `${name} gap` }, hasSigns && h('span', { class: 'sign' }), t('lines.empty', { n: row.gap }));
    }
    if (row.t === '…') return h('li', { class: name }, t('lines.same'));
    const cut = isWide(row) && !this.open.has(index);
    return h(
      'li',
      { class: name },
      hasSigns && h('span', { class: 'sign', 'aria-hidden': 'true' }, sign),
      words && h('span', { class: 'sr' }, t(words), ' '),
      // With a line break in it, an empty line is still there when somebody copies the text by hand.
      row.s === '' ? h('span', { class: 'line' }, h('br')) : theirs(cut ? startOf(row.s, LONG_LINE) : row.s, 'span', { class: 'line' }),
      cut &&
        button(t('lines.wide', { n: row.s.length - LONG_LINE }), () => {
          this.open.add(index);
          this.reveal();
        }),
    );
  }
}

const count = (lines, sign) => lines.reduce((sum, line) => sum + (line.t === sign ? 1 : 0), 0);

/** Whether some of it is not shown at first. */
export const isLong = (diff) => diff.length > FIRST_FILES || diff.some(({ lines }) => !isShort(rowsOf(lines)));

/** How many bytes the new version of a file has, if it can't be shown. Otherwise null. */
function sizeOfHidden(lines) {
  const last = lines.at(-1);
  const found = lines.length <= 2 && last?.t === '+' ? NOT_SHOWN.exec(last.s) : null;
  return found && Number(found[1]);
}

/** Whether nobody can see here what is new in this file. */
export const isNotShown = (lines) => sizeOfHidden(lines) !== null;

/** The number of hidden characters in what is new. */
const hiddenIn = (diff) =>
  diff.reduce((sum, { lines }) => sum + lines.reduce((n, line) => n + (line.t === '-' ? 0 : countHidden(line.s)), 0), 0);

export function hiddenWarning(count) {
  return count > 0 && note('warn', t('hidden.found', { n: count }), t('hidden.found.hint'));
}

/** A whole difference, which can have several files. */
export class Changes extends Part {
  files = FIRST_FILES;
  done = new Set();

  view({ diff, mono = false }) {
    const real = diff.filter(({ lines }) => lines.length > 0);
    if (real.length === 0) return h('p', { class: 'quiet' }, t('lines.none'));
    const rest = real.length - this.files;
    return h(
      'div',
      { class: 'changes' },
      hiddenWarning(hiddenIn(real)),
      real.slice(0, this.files).map((file, index) => this.file(file, index, real, mono)),
      rest > 0 &&
        button(t('lines.files', { n: rest }), () => {
          this.files = real.length;
          this.update();
          this.check(real);
        }),
    );
  }

  file({ file, lines }, index, real, mono) {
    const size = sizeOfHidden(lines);
    const added = count(lines, '+');
    const gone = count(lines, '-');
    const allNew = added === lines.length;
    const about = allNew ? t('lines.all_new', { n: added }) : t('lines.count', { added, gone });
    return h(
      'section',
      { class: 'change', key: index },
      h('p', { class: 'change-head' }, file !== null && theirs(file, 'strong', { class: 'path' }), h('span', null, size === null ? about : fileSize(size))),
      size === null
        ? h(Lines, {
            lines,
            className: `${mono ? 'mono' : ''} ${allNew ? 'all-new' : ''}`,
            onall: () => {
              this.done.add(index);
              this.check(real);
            },
          })
        : note('warn', t('lines.not_shown'), t('lines.not_shown.hint')),
    );
  }

  /** Tell the screen once everything was shown. */
  check(real) {
    const isAll = this.files >= real.length && real.every(({ lines }, index) => this.done.has(index) || isShort(rowsOf(lines)));
    if (isAll) this.props.onall?.();
  }
}
