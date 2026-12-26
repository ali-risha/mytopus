// A field for a longer text. A text field can't show hidden characters, so it says below that there are some.

import { askFirst } from './dialog.js';
import { h, Part } from './dom.js';
import { countHidden, withoutHidden } from './hidden.js';
import { guardWith } from './router.js';
import { t } from './text.js';
import { button, Field, note } from './ui.js';

/** `initial` is the first text, `changed(text)` is called for every change. */
export class TextBox extends Part {
  view({ initial, changed, rows = 10, mono = false, ...props }) {
    this.text ??= initial;
    const hidden = countHidden(this.text);
    return h(
      'div',
      { class: 'textbox' },
      h(Field, {
        ...props,
        tag: 'textarea',
        dir: 'auto',
        rows,
        class: mono ? 'mono' : '',
        spellcheck: mono ? 'false' : 'true',
        value: this.text,
        oninput: (event) => this.take(event.target.value),
      }),
      hidden > 0 && note('warn', t('hidden.found', { n: hidden }), t('hidden.edit.hint'), button(t('hidden.remove'), () => this.take(withoutHidden(this.text)))),
    );
  }

  take(text) {
    this.text = text;
    this.props.changed(text);
    this.update();
  }
}

/**
 * Ask before what the person wrote is lost. Call it with true as soon as something was written, and with false when it
 * is saved or thrown away.
 */
export function keepSafe(isWritten) {
  guardWith(isWritten ? askToLeave : null);
}

/** True if the person wants to throw away what they wrote. */
export const askToLeave = async () =>
  (await askFirst({ title: t('leave.title'), text: [t('leave.text')], yes: t('leave.yes'), no: t('leave.no'), danger: true })) !== null;
