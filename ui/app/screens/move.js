// Asks into which area something should go.

import { openDialog } from '../lib/dialog.js';
import { h } from '../lib/dom.js';
import { t, visible } from '../lib/text.js';
import { decide, Field } from '../lib/ui.js';

/** `now` is the area it is in at the moment. The answer is the id of the chosen area, or null. */
export function askForArea({ areas, now, title, text }) {
  const others = areas.filter((one) => one.id !== now);
  let area = others[0].id;
  return openDialog({
    title,
    inside: ({ close }) =>
      h(
        'form',
        { class: 'dialog-body', onsubmit: () => close(area) },
        h('p', null, text),
        h(Field, {
          label: t('memory.area'),
          tag: 'select',
          initial: area,
          options: others.map((one) => ({ value: one.id, label: visible(one.title) })),
          onchange: (event) => {
            area = event.target.value;
          },
        }),
        h('div', { class: 'dialog-foot' }, decide(t('move'), null, { kind: 'main', type: 'submit' }), decide(t('cancel'), () => close(null))),
      ),
  });
}
