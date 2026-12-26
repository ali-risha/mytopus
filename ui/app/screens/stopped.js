// When the app can't go on: the keys or the files of the brain can't be read, this computer was removed, a newer Mytopus is
// needed, the memory is not there any more, or the program does not answer. Says what happened, whether anything is lost,
// and what to do.

import { askFirst } from '../lib/dialog.js';
import { h, Part } from '../lib/dom.js';
import { act, live, look } from '../lib/live.js';
import { tell } from '../lib/news.js';
import { t } from '../lib/text.js';
import { say } from '../lib/theirs.js';
import { button, drawing, note, programNote, wordsFor } from '../lib/ui.js';

const WHY = new Map([
  ['locked', ['stopped.locked', 'stopped.locked.text', 'stopped.locked.hint']],
  ['damaged', ['stopped.damaged', 'stopped.damaged.text', 'stopped.damaged.hint']],
  ['removed', ['stopped.removed', 'stopped.removed.text', 'stopped.removed.hint']],
  ['newer', ['stopped.newer', 'stopped.newer.text', 'stopped.newer.hint']],
  ['new', ['stopped.new', 'stopped.new.text', 'stopped.new.hint']],
]);

/** `setUp(first)` opens the set-up, see there. */
export class Stopped extends Part {
  /** What did not work when Mytopus was taken out of the agents. Null as long as nobody asked for it. */
  problems = null;

  opened() {
    document.title = t('app.name');
  }

  view({ phase, error }) {
    const known = WHY.get(phase);
    const { message, hint } = known ? { message: t(known[0]), hint: [t(known[1]), ' ', t(known[2])] } : wordsFor(error);
    // Why something can't be read is different each time, and only the program knows it. The other reasons are all here.
    const notices = phase === 'locked' || phase === 'damaged' ? live.state.notices : [];
    return h(
      'main',
      { class: 'stopped' },
      drawing('worried'),
      // This page takes the place of everything else, so a screen reader has to hear about it.
      h('h1', { tabindex: -1, focus: true }, message),
      hint && h('p', null, hint),
      notices.map((notice) => h('div', { key: notice.id }, programNote(notice.level, notice))),
      this.result(),
      // Without its key, this page can't try anything again.
      !['closed', 'over'].includes(error?.code) && h('div', { class: 'actions' }, this.actions(phase)),
    );
  }

  /** What helps most comes first. */
  actions(phase) {
    const { setUp } = this.props;
    const tryAgain = (kind) => button(t('again'), () => this.tryAgain(), { kind });
    const setUpAgain = (kind) => button(t('stopped.again'), () => setUp('again'), { kind });
    switch (phase) {
      case 'removed':
        return [
          button(t('stopped.removed.add'), () => setUp('join'), { kind: 'main' }),
          this.problems?.length !== 0 && button(t('stopped.agents'), () => this.leaveAgents()),
        ];
      case 'damaged':
        return [setUpAgain('main'), tryAgain()];
      case 'locked':
        return [tryAgain('main'), setUpAgain()];
      default:
        return tryAgain('main');
    }
  }

  async tryAgain() {
    await look();
    // Otherwise it would look as if the button did nothing.
    if (live.error || live.state.phase === this.props.phase) tell(t('stopped.still'));
  }

  /** The agents here would go on with what they know from the brain, and with tools that no longer work. */
  async leaveAgents() {
    const answer = await askFirst({
      title: t('stopped.agents.title'),
      text: [t('stopped.agents.text')],
      yes: t('stopped.agents.yes'),
      act: () => act('agents.disconnect_all'),
    });
    if (!answer) return;
    this.problems = answer.problems;
    this.update();
  }

  result() {
    if (!this.problems) return null;
    // The button for it is gone now. The focus comes here instead, so that a screen reader reads it.
    if (this.problems.length === 0) return h('div', { tabindex: -1, focus: true }, note('ok', t('stopped.agents.done')));
    return this.problems.map(({ agent, problem }) => {
      const { message, hint } = wordsFor(problem);
      return h('div', { key: agent }, note('problem', say('stopped.agents.failed', { name: agent }), [message, ' ', hint]));
    });
  }
}
