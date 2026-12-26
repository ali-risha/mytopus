// When the app can't go on: the keys can't be opened, this computer was removed, a newer Mytopus is needed, or the
// program does not answer. Says what happened, whether anything is lost, and what to do.

import { h, Part } from '../lib/dom.js';
import { live, look } from '../lib/live.js';
import { t } from '../lib/text.js';
import { button, drawing, programNote, wordsFor } from '../lib/ui.js';

const WHY = new Map([
  ['locked', ['stopped.locked', 'stopped.locked.text', 'stopped.locked.hint']],
  ['removed', ['stopped.removed', 'stopped.removed.text', 'stopped.removed.hint']],
  ['newer', ['stopped.newer', 'stopped.newer.text', 'stopped.newer.hint']],
]);

export class Stopped extends Part {
  opened() {
    document.title = t('app.name');
  }

  view({ phase, error, addAgain }) {
    const known = WHY.get(phase);
    const { message, hint } = known ? { message: t(known[0]), hint: [t(known[1]), ' ', t(known[2])] } : wordsFor(error);
    // Why the keys can't be read is different each time, and only the program knows it. The other reasons are all here.
    const notices = phase === 'locked' ? live.state.notices : [];
    return h(
      'main',
      { class: 'stopped' },
      drawing('worried'),
      h('h1', { tabindex: -1 }, message),
      hint && h('p', null, hint),
      notices.map((notice) => h('div', { key: notice.id }, programNote(notice.level, notice))),
      h(
        'div',
        { class: 'actions' },
        phase === 'removed'
          ? button(t('stopped.removed.add'), addAgain, { kind: 'main' })
          : button(t('again'), () => look(), { kind: 'main' }),
      ),
    );
  }
}
