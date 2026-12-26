// The recovery kit: show it so that it can be saved, then check that it really was.
//
// The key is only in the memory of this page and on the screen. It is never written anywhere by the app itself, and it
// is gone as soon as this part is taken away.

import { call, saveText } from '../bridge.js';
import { copyText } from '../lib/copy.js';
import { h, Part, pictureAddress } from '../lib/dom.js';
import { live } from '../lib/live.js';
import { tell } from '../lib/news.js';
import { date, t } from '../lib/text.js';
import { say, withBoxes } from '../lib/theirs.js';
import { button, Field, toFirstWrong, trouble } from '../lib/ui.js';

const LONGEST_FILE = 100_000;
const KEY = /AGE-SECRET-KEY-PQ-1[02-9AC-HJ-NP-Z]{58}/;

/** `kit` is from the program. `done()` is called when the person has proved that the kit is saved. */
export class KitSteps extends Part {
  isChecking = false;
  typed = '';
  wrong = null;
  problem = null;

  view({ kit }) {
    return h(
      'div',
      {
        class: 'kit stack',
        ref: (node) => {
          this.node = node;
        },
      },
      this.isChecking ? this.check(kit) : this.show(kit),
    );
  }

  show(kit) {
    return [
      h('p', { key: 'why' }, t('kit.why')),
      h(
        'section',
        { class: 'kit-sheet', key: 'sheet', 'aria-label': t('kit.sheet') },
        h('h2', { class: 'only-print' }, t('kit.sheet')),
        h('p', { class: 'only-print' }, t('kit.sheet.text')),
        h(
          'ol',
          {
            class: 'key',
            role: 'list',
            dir: 'ltr',
            'aria-label': t('kit.key'),
            ref: (node) => {
              this.key = node;
            },
          },
          kit.groups.map((group, index) => h('li', { key: index }, group)),
        ),
        h('img', { class: 'qr', src: pictureAddress(kit.qr), alt: t('kit.qr') }),
        live.state?.copy.label && h('p', { class: 'only-print' }, say('kit.sheet.place', { place: live.state.copy.label })),
        h('p', { class: 'only-print' }, t('kit.sheet.date', { date: date(Date.now()) })),
      ),
      h(
        'div',
        { class: 'actions', key: 'save' },
        button(t('kit.save'), () => this.save(kit), { sign: 'save' }),
        button(t('kit.print'), () => window.print(), { sign: 'print' }),
        button(t('kit.copy'), () => copyText(kit.key, this.key), { sign: 'copy' }),
      ),
      h('p', { class: 'hint', key: 'where' }, t('kit.where')),
      h('div', { class: 'step-foot', key: 'foot' }, button(t('kit.next'), () => this.turn(true), { kind: 'main' })),
    ];
  }

  check(kit) {
    return h(
      'form',
      { key: 'check', onsubmit: () => this.prove() },
      h('h2', { tabindex: -1, focus: true }, t('kit.check')),
      h('p', null, t('kit.check.text')),
      h(Field, {
        label: withBoxes(kit.ask),
        className: 'short',
        value: this.typed,
        wrong: this.wrong,
        autocomplete: 'off',
        autocapitalize: 'characters',
        spellcheck: 'false',
        dir: 'ltr',
        oninput: (event) => {
          this.typed = event.target.value;
        },
      }),
      this.problem && trouble(this.problem),
      h('div', { class: 'step-foot' }, button(t('kit.check.go'), null, { kind: 'main', type: 'submit' }), button(t('kit.again'), () => this.turn(false))),
    );
  }

  turn(isChecking) {
    this.isChecking = isChecking;
    this.typed = '';
    this.wrong = null;
    this.problem = null;
    this.update();
  }

  async save({ file_name: name, file_text: text }) {
    if (await saveText(name, text)) tell(t('kit.saved'));
  }

  async prove() {
    this.wrong = this.typed.trim() ? null : t('field.empty');
    this.problem = null;
    if (!this.wrong) {
      try {
        await call('recovery.confirm', { typed: this.typed });
        this.typed = '';
        this.props.done();
        return;
      } catch (error) {
        if (error.code === 'wrong') this.wrong = [withBoxes(error.message), ' ', error.hint && withBoxes(error.hint)];
        else this.problem = error;
      }
    }
    this.update();
    toFirstWrong(this.node);
  }
}

/** The key in what somebody typed, pasted or opened. If there is none in it, just the letters that are there. */
function keyIn(text) {
  const letters = text.toUpperCase().replace(/\s+/g, '');
  return KEY.exec(letters)?.[0] ?? letters;
}

/** A field for the key of a kit, by hand or from the saved file. Ask take() for it. */
export class KeyField extends Part {
  text = '';
  wrong = null;

  view() {
    return h(
      'div',
      {
        class: 'key-field',
        ref: (node) => {
          this.node = node;
        },
      },
      h(Field, {
        label: t('kit.key'),
        hint: t('kit.key.hint'),
        tag: 'textarea',
        rows: 4,
        class: 'mono',
        dir: 'ltr',
        value: this.text,
        wrong: this.wrong,
        autocomplete: 'off',
        autocapitalize: 'characters',
        spellcheck: 'false',
        oninput: (event) => this.set(event.target.value),
      }),
      h(Field, { label: t('kit.open'), type: 'file', accept: '.txt,text/plain', className: 'file', onchange: (event) => this.open(event.target.files[0]) }),
    );
  }

  set(text, wrong = null) {
    this.text = text;
    this.wrong = wrong;
    this.update();
  }

  async open(file) {
    if (!file) return;
    const found = file.size <= LONGEST_FILE ? KEY.exec((await file.text()).toUpperCase().replace(/\s+/g, '')) : null;
    this.set(found?.[0] ?? '', found ? null : t('kit.open.wrong'));
  }

  /** The key, or null if there is nothing. Then the page says so. */
  take() {
    const key = keyIn(this.text);
    if (key) return key;
    this.set('', t('field.empty'));
    toFirstWrong(this.node);
    return null;
  }

  fail(error) {
    this.set(this.text, [withBoxes(error.message), ' ', error.hint && withBoxes(error.hint)]);
    toFirstWrong(this.node);
  }
}
