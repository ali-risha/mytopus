// Starts the app: language, look, and then either the set-up, the finished app, or the reason why it can't go on.

import { call } from './bridge.js';
import { closeAllDialogs } from './lib/dialog.js';
import { h, mount, Part, whenThingsFail } from './lib/dom.js';
import { live, look, watch } from './lib/live.js';
import { likelyLanguage, useSettings, whenLanguageChanges } from './lib/look.js';
import { startNews, tellProblem, undoNewest } from './lib/news.js';
import { isGuarded, startRouter } from './lib/router.js';
import { languageNow, t, useLanguage } from './lib/text.js';
import { drawing, loading } from './lib/ui.js';
import { Setup } from './screens/setup.js';
import { Shell } from './screens/shell.js';
import { Stopped } from './screens/stopped.js';

class App extends Part {
  /** The set-up goes on until its last step, also after the program says that it is ready. */
  settingUp = null;
  /** This page has shown the finished app. */
  wasReady = false;
  known = '';

  opened() {
    watch(() => this.changed());
    whenLanguageChanges(() => this.update());
    startRouter(() => {
      closeAllDialogs();
      // Maybe it works again. A new address that is opened in this page comes this way too.
      if (live.error) look();
      if (this.shell?.isOpen) this.shell.arrived();
    });
    look();
  }

  async changed() {
    if (live.state?.phase === 'ready' && !this.settingUp) this.wasReady = true;
    const now = JSON.stringify([live.state, live.error?.code]);
    if (now === this.known) return;
    this.known = now;
    // What a dialog asks makes no sense any more when the brain behind it can't be opened.
    if (live.error?.code === 'over' || (live.state && live.state.phase !== 'ready')) closeAllDialogs();
    // A page that was ready never asks for the recovery key all of a sudden. That is what a trick would look like.
    if (live.state?.phase === 'new' && !this.wasReady) this.settingUp ??= 'start';
    // Before the set-up, the program can't know the language of the person. The browser does.
    if (live.state && live.state.phase !== 'new' && !this.hasSettings && !this.settingUp) await this.takeSettings();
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
    const { state, error } = live;
    if (error?.code === 'over') return h(Stopped, { key: 'over', error });
    if (!state) return error ? h(Stopped, { error }) : h(Starting);
    if (this.settingUp) return h(Setup, { first: this.settingUp, done: () => this.finish() });
    if (state.phase !== 'ready') return h(Stopped, { key: state.phase, phase: state.phase, addAgain: () => this.addAgain() });
    return h(Shell, {
      ref: (shell) => {
        this.shell = shell;
      },
    });
  }

  addAgain() {
    this.settingUp = 'join';
    this.update();
  }

  /** The set-up is over. From now on the program keeps the language too. */
  async finish() {
    this.settingUp = null;
    this.hasSettings = true;
    this.update();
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
window.addEventListener('beforeunload', (event) => {
  if (isGuarded()) event.preventDefault();
});

whenThingsFail(broken, tellProblem);
await useLanguage(likelyLanguage());
startNews(document.getElementById('news'));
mount(document.getElementById('app'), h(App));
