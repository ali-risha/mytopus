// Write something new, or change what is there.

import { call } from '../bridge.js';
import { h, Part } from '../lib/dom.js';
import { Changes } from '../lib/lines.js';
import { act } from '../lib/live.js';
import { tell, tellProblem } from '../lib/news.js';
import { t, visible } from '../lib/text.js';
import { askToLeave, keepSafe, TextBox } from '../lib/textbox.js';
import { say, theirs } from '../lib/theirs.js';
import { button, Field, Fold, note, Tick, toFirstWrong, trouble } from '../lib/ui.js';
import { isCode, whoSaved } from '../lib/words.js';

// What a person can write from scratch. Tasks have their own screen, and connections to tools come from an agent.
const NEW_KINDS = [
  ['fact', 'kind.fact', 'kind.fact.hint'],
  ['instruction', 'kind.instruction', 'kind.instruction.hint'],
  ['skill', 'kind.skill', 'kind.skill.hint'],
];
const LONGEST_SKILL_NAME = 64;

const asTags = (text) => [...new Set(text.split(',').map((tag) => tag.trim()).filter(Boolean))];

/** A skill starts with a few lines that tell agents its name and when to use it. */
function skillText(title, when, text) {
  const name = title
    .normalize('NFKD')
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .slice(0, LONGEST_SKILL_NAME)
    .replace(/^-+|-+$/g, '');
  return `---\nname: ${name || 'my-skill'}\ndescription: ${JSON.stringify(when.trim() || title.trim())}\n---\n\n${text}`;
}

/** `one` is the answer of items.get, or nothing for something new. `done(id)` is called after saving, `done()` if not. */
export class Editor extends Part {
  constructor(props) {
    super(props);
    const { one, area } = props;
    /** As it was when the person began. Somebody else can change it meanwhile. */
    this.one = one;
    this.isNew = !one;
    this.heads = one?.heads;
    this.kind = one?.item.kind ?? 'fact';
    this.title = one?.item.title ?? '';
    this.text = one?.text ?? '';
    this.area = one?.item.area ?? area;
    this.tags = one?.item.tags.join(', ') ?? '';
    this.when = '';
    this.files = new Map();
  }

  closed() {
    keepSafe(false);
  }

  wrong = {};
  problem = null;

  set(values) {
    Object.assign(this, values);
    this.wrong = {};
    keepSafe(this.isTouched);
    this.update();
  }

  /** Whether there is something to lose. */
  get isTouched() {
    const { one } = this;
    if (!one) return Boolean(this.title.trim() || this.text.trim());
    return (
      this.title !== one.item.title ||
      this.text !== one.text ||
      this.area !== one.item.area ||
      asTags(this.tags).join() !== one.item.tags.join() ||
      this.files.size > 0
    );
  }

  view({ areas }) {
    const { one } = this;
    const isSkill = this.kind === 'skill';
    return h(
      'form',
      {
        onsubmit: () => this.save(),
        ref: (node) => {
          this.node = node;
        },
      },
      this.isNew &&
        h(
          'fieldset',
          { class: 'choices' },
          h('legend', null, t('editor.kind')),
          NEW_KINDS.map(([kind, name, hint]) =>
            h(Tick, { key: kind, type: 'radio', name: 'kind', label: t(name), hint: t(hint), checked: this.kind === kind, onchange: () => this.set({ kind }) }),
          ),
        ),
      h(Field, {
        label: t('editor.title'),
        value: this.title,
        wrong: this.wrong.title,
        dir: 'auto',
        maxlength: 300,
        autocomplete: 'off',
        oninput: (event) => this.set({ title: event.target.value }),
      }),
      this.isNew &&
        isSkill &&
        h(Field, { label: t('editor.when'), hint: t('editor.when.hint'), value: this.when, dir: 'auto', maxlength: 1000, autocomplete: 'off', oninput: (event) => this.set({ when: event.target.value }) }),
      h(TextBox, {
        label: isSkill && !this.isNew ? t('editor.skill') : t('editor.text'),
        initial: this.text,
        wrong: this.wrong.text,
        rows: 12,
        mono: isCode(this.kind) || (isSkill && !this.isNew),
        changed: (text) => this.set({ text }),
      }),
      one?.files
        .filter((file) => file.text !== null)
        .map((file) =>
          h(Fold, {
            key: file.path,
            sign: 'agent-file',
            label: theirs(file.path),
            inside: () => h(TextBox, { label: t('editor.file'), initial: file.text, mono: true, changed: (text) => this.changeFile(file, text) }),
          }),
        ),
      h(Field, {
        label: t('memory.area'),
        hint: t('editor.area.hint'),
        tag: 'select',
        value: this.area,
        options: areas.map((area) => ({ value: area.id, label: visible(area.title) })),
        onchange: (event) => this.set({ area: event.target.value }),
      }),
      h(Fold, {
        label: t('editor.tags.open'),
        inside: () =>
          h(Field, { label: t('memory.tags'), hint: t('editor.tags.hint'), value: this.tags, dir: 'auto', autocomplete: 'off', oninput: (event) => this.set({ tags: event.target.value }) }),
      }),
      this.problem && this.explain(),
      h('div', { class: 'actions' }, button(t('save'), null, { kind: 'main', type: 'submit' }), button(t('cancel'), () => this.leave())),
    );
  }

  changeFile(file, text) {
    if (text === file.text) this.files.delete(file.path);
    else this.files.set(file.path, text);
    keepSafe(this.isTouched);
  }

  async leave() {
    if (this.isTouched && !(await askToLeave())) return;
    keepSafe(false);
    this.props.done();
  }

  async save(more = {}) {
    this.wrong = {
      title: this.title.trim() ? undefined : t('editor.title.missing'),
      text: this.text.trim() ? undefined : t('editor.text.missing'),
    };
    this.problem = null;
    if (this.wrong.title || this.wrong.text) {
      this.update();
      toFirstWrong(this.node);
      return;
    }
    const { one } = this;
    const request = {
      kind: this.kind,
      area: this.area,
      title: this.title.trim(),
      text: this.isNew && this.kind === 'skill' ? skillText(this.title, this.when, this.text) : this.text,
      tags: asTags(this.tags),
      ...more,
    };
    if (one) Object.assign(request, { id: one.item.id, heads: this.heads });
    if (this.files.size > 0) request.files = [...this.files].map(([path, text]) => ({ path, text }));
    try {
      const { id } = await act('items.save', request);
      keepSafe(false);
      tell(say('saved', { title: request.title }));
      this.props.done(id);
    } catch (error) {
      this.problem = error;
      if (error.code === 'changed') await this.loadTheirs();
      this.update();
    }
  }

  /** Somebody else was faster. Show what they did, so that the person can decide. */
  async loadTheirs() {
    const { id } = this.one.item;
    try {
      const newest = await call('items.get', { id });
      const { diff } = await call('items.version', { id, version: newest.heads.at(-1) });
      this.theirs = { heads: newest.heads, by: newest.item.by, diff };
    } catch (error) {
      tellProblem(error);
    }
  }

  explain() {
    const { code, message, hint } = this.problem;
    // Read out at once, because it says why the text is not saved.
    const why = theirs(message, 'span', { role: 'alert' });
    if (code === 'secret') {
      return note('warn', why, hint && theirs(hint), button(t('editor.secret.save'), () => this.save({ even_if_secret: true })));
    }
    if (code === 'changed' && this.theirs) {
      return note(
        'warn',
        why,
        t('editor.changed.safe'),
        [
          h('p', { key: 'who' }, say('editor.changed.by', { who: h('span', null, whoSaved(this.theirs.by)) })),
          h(Changes, { key: 'what', diff: this.theirs.diff, mono: isCode(this.kind) }),
          button(t('editor.changed.mine'), () => {
            this.heads = this.theirs.heads;
            return this.save();
          }),
          button(t('editor.changed.theirs'), () => {
            keepSafe(false);
            this.props.done(this.one.item.id);
          }),
        ],
      );
    }
    return trouble(this.problem);
  }
}
