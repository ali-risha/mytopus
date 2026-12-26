// Puts a text into the clipboard.

import { openDialog } from './dialog.js';
import { h } from './dom.js';
import { countHidden, withoutHidden } from './hidden.js';
import { hiddenWarning, Lines } from './lines.js';
import { tell } from './news.js';
import { t } from './text.js';
import { button } from './ui.js';

/**
 * `node` is where the text can be seen. If the clipboard can't be used directly, the text is selected there and copied
 * like by hand. `done` is what to say then. Returns whether it worked.
 */
export async function copyText(text, node, done = t('copied')) {
  try {
    await navigator.clipboard.writeText(text);
  } catch {
    if (!copyByHand(text, node)) {
      tell(t('copied.failed'), { level: 'warn' });
      return false;
    }
  }
  tell(done);
  return true;
}

/** Take a copied key out of the clipboard again, because every program can read what is in there. */
export async function clearCopied() {
  try {
    await navigator.clipboard.writeText('');
    tell(t('copied.cleared'));
  } catch {
    tell(t('copied.not_cleared'), { level: 'warn' });
  }
}

/** Browsers only do it if something is selected. What they take is exactly `text` anyway, not what the page looks like. */
function copyByHand(text, node) {
  const give = (event) => {
    event.clipboardData.setData('text/plain', text);
    event.preventDefault();
  };
  getSelection().selectAllChildren(node);
  document.addEventListener('copy', give);
  const isCopied = document.execCommand('copy');
  document.removeEventListener('copy', give);
  return isCopied;
}

/** Show a text that goes into another program. `mono` is for texts that are more like a settings file. */
export function offerText({ title, intro, text, mono = false }) {
  let shown = null;
  return openDialog({
    title,
    wide: true,
    inside: ({ close }) =>
      h(
        'div',
        { class: 'dialog-body' },
        h('p', null, intro),
        hiddenWarning(countHidden(text)),
        h(
          'div',
          {
            class: 'to-copy',
            tabindex: 0,
            role: 'region',
            'aria-label': t('copy.text'),
            ref: (node) => {
              shown = node;
            },
          },
          h(Lines, { text, className: mono ? 'mono page' : 'page' }),
        ),
        h(
          'div',
          { class: 'dialog-foot' },
          // Without what nobody can see, so that the other program gets what the person has read.
          button(t('copy.go'), () => copyText(withoutHidden(text), shown), { kind: 'main', sign: 'copy' }),
          button(t('close'), () => close(null)),
        ),
      ),
  });
}
