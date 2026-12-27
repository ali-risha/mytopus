// Starts the app: language, look, and then either the set-up, the finished app, or the reason why it can't go on.

import { call } from './bridge.js';
import { closeAllDialogs } from './lib/dialog.js';
import { h, mount, Part, whenThingsFail } from './lib/dom.js';
import { whenBegun } from './lib/flow.js';
import { live, look, watch } from './lib/live.js';
import { likelyLanguage, useSettings, whenLanguageChanges } from './lib/look.js';
import { clearNews, startNews, tell, tellProblem, undoNewest } from './lib/news.js';
import { go, isGuarded, startRouter } from './lib/router.js';
import { languageNow, t, useLanguage } from './lib/text.js';
import { drawing, loading } from './lib/ui.js';
import { Regain } from './screens/regain.js';
import { NewBrain } from './screens/renew.js';
import { Setup } from './screens/setup.js';
import { Shell } from './screens/shell.js';
import { Stopped } from './screens/stopped.js';

// These take the whole window too: getting this computer back in, and a new brain that knows what the old one knows.
const OTHER_WAYS = new Set(['regain', 'renew']);
// With these, somebody can read the brain, so a new one can take over what is in it.
const CAN_BE_READ = new Set(['ready', 'removed', 'contested']);

class App extends Part {
  /**
   * Where the set-up has begun, or one of the other ways. It goes on until its last step, also after the program says that
   * it is ready.
   */
  settingUp = null;
  /** The brain could be used when the person began it. */
  wasFine = false;
  /** This page has shown the finished app. */
  wasReady = false;
  known = '';
  shown = '';

  opened() {
    watch(() => this.changed());
    whenLanguageChanges(() => this.update());
    whenBegun((first) => this.setUp(first));
    startRouter(() => {
      closeAllDialogs();
      // Maybe it works again. A new address that is opened in this page comes this way too.
      if (live.error) look();
      if (this.shell?.isOpen) this.shell.arrived();
    });
    look();
  }

  async changed() {
    const isReady = live.state?.phase === 'ready';
    // The brain here was locked, or this computer was shut out, and that is over by itself.
    if (isReady && this.settingUp && this.settingUp !== 'start' && !this.wasFine && !this.setup.hasBegun) {
      this.settingUp = null;
      tell(t('setup.again.works'));
    }
    if (isReady && !this.settingUp) this.wasReady = true;
    const now = JSON.stringify([live.state, live.error?.code]);
    if (now === this.known) return;
    this.known = now;
    // A page that was ready never asks for the recovery key all of a sudden. That is what a trick would look like.
    if (live.state?.phase === 'new' && !this.wasReady) this.settingUp ??= 'start';
    // Before the set-up, the program can't know the language of the person. The browser does.
    if (live.state && live.state.phase !== 'new' && !this.hasSettings && !this.settingUp) await this.takeSettings();
    this.show();
  }

  /** What fills the window: a phase of the program, or one of the pages that take its place. */
  get page() {
    const { state, error } = live;
    if (error?.code === 'over') return 'over';
    if (!state) return error ? 'error' : 'starting';
    if (OTHER_WAYS.has(this.settingUp)) return this.settingUp;
    return this.settingUp ? 'setup' : state.phase;
  }

  /**
   * What a dialog asks makes no sense any more when the page behind it is gone, for example because this computer was
   * removed. But if only something else changed, the person is not disturbed.
   */
  show() {
    if (this.page !== this.shown) closeAllDialogs();
    // The program has ended, so nothing can be undone any more.
    if (this.page === 'over') clearNews();
    this.shown = this.page;
    this.update();
  }

  async takeSettings() {
    try {
      await useSettings(await call('settings.get'));
      this.hasSettings = true;
    } catch {
      // The app works with its usual look too. It asks again with the next change.
    }
  }

  view() {
    const { page } = this;
    // Whatever is begun, this is where to ask whether it can still be ended.
    const ref = (part) => {
      this.setup = part;
    };
    const leave = () => this.setUp(null);
    switch (page) {
      case 'starting':
        return h(Starting);
      case 'over':
      case 'error':
        return h(Stopped, { key: page, error: live.error });
      case 'setup':
        return h(Setup, {
          key: this.settingUp,
          first: this.settingUp,
          isLocked: live.state?.phase === 'locked',
          // The very first page has nothing behind it.
          leave: this.settingUp === 'start' ? null : leave,
          renew: CAN_BE_READ.has(live.state?.phase) ? () => this.setUp('renew') : null,
          done: () => this.finish(),
          ref,
        });
      case 'regain':
        return h(Regain, { leave, done: () => this.goOn('home'), ref });
      case 'renew':
        return h(NewBrain, { leave, done: (screen) => this.goOn(screen), ref });
      case 'ready':
        return h(Shell, {
          ref: (shell) => {
            this.shell = shell;
          },
        });
      default:
        return h(Stopped, { key: page, phase: page, setUp: (first) => this.setUp(first) });
    }
  }

  /** Begin the set-up on this page of it, or leave it. */
  setUp(first) {
    this.wasFine = live.state?.phase === 'ready';
    this.settingUp = first;
    this.show();
  }

  /** Back into the finished app, after one of the other ways. */
  goOn(screen) {
    go(screen);
    this.setUp(null);
    look();
  }

  /** The set-up is over. From now on the program keeps the language too. */
  async finish() {
    this.settingUp = null;
    this.hasSettings = true;
    this.show();
    look();
    await call('settings.set', { language: languageNow() });
  }
}

/** Says that it is loading, but only if that takes long enough to notice. */
class Starting extends Part {
  opened() {
    setTimeout(() => {
      this.isLate = true;
      this.update();
    }, 400);
  }

  view() {
    return h('main', { class: 'stopped' }, drawing('calm'), this.isLate && loading());
  }
}

let isBroken = false;

/** Something in the app itself is broken. Then a plain page is better than half a screen. */
function broken(error) {
  console.error(error);
  // The rest of the app does not know about it and goes on in the background. The plain page stays as it is.
  if (isBroken) return;
  isBroken = true;
  const root = document.getElementById('app');
  root.replaceChildren();
  mount(
    root,
    h(
      'main',
      { class: 'stopped' },
      drawing('worried'),
      h('h1', null, t('broken')),
      h('p', null, t('broken.hint')),
      h('button', { type: 'button', class: 'button main', onclick: () => location.reload() }, t('broken.again')),
    ),
  );
}

document.addEventListener('keydown', (event) => {
  const isUndo = event.key.toLowerCase() === 'z' && (event.ctrlKey || event.metaKey) && !event.shiftKey && !event.altKey;
  if (isUndo && !event.target.closest('input, textarea, select') && undoNewest()) event.preventDefault();
});
// Safari, and so the desktop app on a Mac, does not give the focus to a button or a choice that is clicked. Then it could
// not come back to it after a dialog, and Enter would not go on after a choice.
document.addEventListener(
  'click',
  ({ target }) => {
    const clicked = target.closest('button, summary, input[type=radio], input[type=checkbox]');
    if (clicked && !clicked.contains(document.activeElement)) clicked.focus({ preventScroll: true });
  },
  true,
);
window.addEventListener('beforeunload', (event) => {
  if (isGuarded()) event.preventDefault();
});

whenThingsFail(broken, tellProblem);
await useLanguage(likelyLanguage());
startNews(document.getElementById('news'));
mount(document.getElementById('app'), h(App));
