// The passwords and keys that tool connections need. A connection only names one, and every computer keeps its own.
// A saved one is never shown, and a typed one is only in its field until it is saved or the field is closed.

import { askFirst } from '../lib/dialog.js';
import { h, Part } from '../lib/dom.js';
import { act } from '../lib/live.js';
import { tell } from '../lib/news.js';
import { t } from '../lib/text.js';
import { say, theirs } from '../lib/theirs.js';
import { button, Field, icon, toFirstWrong, trouble } from '../lib/ui.js';

/** `secrets` is from the program. `changed()` loads them again. */
export class Secrets extends Part {
  view({ secrets, changed }) {
    return h(
      'section',
      null,
      h('h2', null, t('secrets.title')),
      h('p', { class: 'intro' }, t('secrets.text')),
      h('ul', { class: 'cards', role: 'list' }, secrets.map((secret) => h(Secret, { key: secret.name, secret, changed }))),
    );
  }
}

class Secret extends Part {
  isTyping = false;
  value = '';
  wrong = null;
  problem = null;

  view({ secret }) {
    const { name, tools, saved } = secret;
    const label = t(saved ? 'secrets.replace' : 'secrets.type');
    return h(
      'li',
      { class: 'card' },
      h('h3', null, theirs(name)),
      tools.length > 0 && h('p', null, t('secrets.for'), ' ', tools.map((tool, index) => [index > 0 && ', ', theirs(tool)])),
      h('p', { class: 'state' }, icon(saved ? 'ok' : 'warn'), t(saved ? 'secrets.saved' : 'secrets.missing')),
      this.isTyping
        ? this.form()
        : h(
            'div',
            { class: 'actions' },
            button(label, () => this.turn(true), { 'aria-label': t('for_one', { action: label, title: name }) }),
            saved && button(t('delete'), () => this.delete(secret), { sign: 'delete', 'aria-label': t('for_one', { action: t('delete'), title: name }) }),
          ),
    );
  }

  form() {
    return h(
      'form',
      {
        onsubmit: () => this.save(),
        ref: (node) => {
          this.node = node;
        },
      },
      h(Field, {
        label: t('secrets.value'),
        type: 'password',
        autocomplete: 'off',
        focus: true,
        value: this.value,
        wrong: this.wrong,
        oninput: (event) => {
          this.value = event.target.value;
        },
      }),
      this.problem && trouble(this.problem),
      h('div', { class: 'actions' }, button(t('save'), null, { type: 'submit' }), button(t('cancel'), () => this.turn(false))),
    );
  }

  turn(isTyping) {
    Object.assign(this, { isTyping, value: '', wrong: null, problem: null });
    this.update();
  }

  async save() {
    const { secret, changed } = this.props;
    this.wrong = this.value ? null : t('field.empty');
    this.problem = null;
    if (this.value) {
      try {
        await act('secrets.set', { name: secret.name, value: this.value });
        this.turn(false);
        tell(say('saved', { title: secret.name }));
        await changed();
        return;
      } catch (error) {
        this.problem = error;
      }
    }
    this.update();
    if (this.wrong) toFirstWrong(this.node);
  }

  async delete({ name }) {
    const isGone = await askFirst({
      title: t('secrets.delete.title'),
      text: [say('secrets.delete.text', { name })],
      yes: t('delete'),
      danger: true,
      act: () => act('secrets.delete', { name }),
    });
    if (!isGone) return;
    tell(say('deleted', { title: name }));
    await this.props.changed();
  }
}
