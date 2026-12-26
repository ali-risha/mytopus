// When the app can't go on: the keys or the files of the brain can't be read, this computer was shut out, a newer Mytopus is
// needed, the memory is not there any more, or the program does not answer. Says what happened, whether anything is lost,
// and what to do.

import { call } from '../bridge.js';
import { askFirst } from '../lib/dialog.js';
import { h, Part } from '../lib/dom.js';
import { act, live, look } from '../lib/live.js';
import { tell } from '../lib/news.js';
import { t } from '../lib/text.js';
import { say } from '../lib/theirs.js';
import { button, drawing, note, programNote, wordsFor } from '../lib/ui.js';
import { shutOutBy } from './computers.js';

const WHY = new Map([
  ['locked', ['stopped.locked', 'stopped.locked.text', 'stopped.locked.hint']],
  ['damaged', ['stopped.damaged', 'stopped.damaged.text', 'stopped.damaged.hint']],
  ['removed', ['stopped.removed', 'stopped.removed.text', 'stopped.removed.hint']],
  ['contested', ['stopped.contested', 'stopped.contested.text', 'stopped.contested.hint']],
  ['newer', ['stopped.newer', 'stopped.newer.text', 'stopped.newer.hint']],
  ['new', ['stopped.new', 'stopped.new.text', 'stopped.new.hint']],
]);
// Another computer or a recovery kit has decided that this computer is out.
const SHUT_OUT = new Set(['removed', 'contested']);
const PAUSE = 1_000;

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
      SHUT_OUT.has(phase) && this.whoDidIt(live.state),
      hint && h('p', null, hint),
      notices.map((notice) => h('div', { key: notice.id }, programNote(notice.level, notice))),
      phase === 'removed' && this.wasItYou(live.state),
      // As long as the copy can't be reached, this computer does not hear that it is in again.
      SHUT_OUT.has(phase) && live.state.copy.problem && programNote('problem', live.state.copy.problem),
      this.result(),
      // Without its key, this page can't try anything again.
      !['closed', 'over'].includes(error?.code) && h('div', { class: 'actions' }, this.actions(phase)),
    );
  }

  whoDidIt({ removed_by: doers }) {
    return doers.map((doer) => h('p', { key: doer.id }, shutOutBy(doer)));
  }

  /** Somebody else can have done it, with a stolen computer or a stolen kit. */
  wasItYou({ removed_by: doers }) {
    const computers = doers.filter(({ name }) => name !== null).length;
    const what = computers > 0 ? t('stopped.not_you.computer', { n: computers }) : t('stopped.not_you.kit');
    return note('warn', t('stopped.not_you'), [t('stopped.not_you.first'), ' ', what, ' ', t('stopped.not_you.else')]);
  }

  /** What helps most comes first. */
  actions(phase) {
    const { setUp } = this.props;
    const tryAgain = (kind) => button(t('again'), () => this.tryAgain(), { kind });
    const setUpAgain = (kind) => button(t('stopped.again'), () => setUp('again'), { kind });
    const leaveAgents = () => this.problems?.length !== 0 && button(t('stopped.agents'), () => this.leaveAgents());
    switch (phase) {
      case 'removed':
        return [
          button(t('stopped.removed.add'), () => setUp('join'), { kind: 'main' }),
          button(t('setup.recover'), () => setUp('recover')),
          leaveAgents(),
        ];
      case 'contested':
        return [tryAgain('main'), setUpAgain(), leaveAgents()];
      case 'damaged':
        return [setUpAgain('main'), tryAgain()];
      case 'locked':
        return [tryAgain('main'), setUpAgain()];
      default:
        return tryAgain('main');
    }
  }

  async tryAgain() {
    const { phase } = this.props;
    const isSame = () => Boolean(live.error) || live.state.phase === phase;
    if (phase === 'contested') await this.lookIntoCopy(isSame);
    else await look();
    // Otherwise it would look as if the button did nothing.
    if (isSame()) tell(t(phase === 'contested' && !live.error ? 'stopped.contested.still' : 'stopped.still'));
  }

  /** The person decides on another computer, and this one only hears of it from the encrypted copy. */
  async lookIntoCopy(isSame) {
    await call('copy.now');
    await look();
    while (this.isOpen && !live.error && isSame() && live.state.copy.busy) {
      await new Promise((resolve) => setTimeout(resolve, PAUSE));
      await look();
    }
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
