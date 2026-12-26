// The frame of the finished app: the list of screens, the state of the copy, and the open screen.

import { focusOn, h, Part } from '../lib/dom.js';
import { live } from '../lib/live.js';
import { here, linkTo } from '../lib/router.js';
import { number, t } from '../lib/text.js';
import { say } from '../lib/theirs.js';
import { brand, icon, since, trouble } from '../lib/ui.js';
import { Agents } from './agents.js';
import { Areas } from './areas.js';
import { Chats } from './chats.js';
import { Computers } from './computers.js';
import { Home } from './home.js';
import { Memory } from './memory.js';
import { Settings } from './settings.js';
import { Tasks } from './tasks.js';
import { Waiting } from './waiting.js';

/** `isSplit` says that the screen has a list with a reading pane beside it. */
const SCREENS = new Map([
  ['home', { view: Home, title: 'nav.home' }],
  ['memory', { view: Memory, title: 'nav.memory', isSplit: true }],
  ['waiting', { view: Waiting, title: 'nav.waiting', isSplit: true }],
  ['tasks', { view: Tasks, title: 'nav.tasks' }],
  ['chats', { view: Chats, title: 'nav.chats', isSplit: true }],
  ['agents', { view: Agents, title: 'nav.agents' }],
  ['areas', { view: Areas, title: 'nav.areas' }],
  ['computers', { view: Computers, title: 'nav.computers' }],
  ['settings', { view: Settings, title: 'nav.settings' }],
]);

export class Shell extends Part {
  menuOpen = false;

  opened() {
    this.lastScreen = this.current.screen;
    this.setTitle();
  }

  /** Another address was opened. */
  arrived() {
    const { screen, id } = this.current;
    const isBackInList = screen === this.lastScreen && id === null;
    this.lastScreen = screen;
    this.menuOpen = false;
    // Every screen starts at its top. Back in a list, the row that was open takes the focus and comes into view.
    if (!isBackInList) window.scrollTo(0, 0);
    this.update();
    this.setTitle();
  }

  get current() {
    const { screen, id } = here();
    return SCREENS.has(screen) ? { screen, id } : { screen: 'home', id: null };
  }

  setTitle() {
    document.title = t('app.title', { screen: t(SCREENS.get(this.current.screen).title), app: t('app.name') });
  }

  view() {
    const { screen, id } = this.current;
    const { view, isSplit } = SCREENS.get(screen);
    return h(
      'div',
      { class: 'app', 'data-menu': this.menuOpen ? 'open' : null },
      h('button', { type: 'button', class: 'skip', onclick: () => focusOn(this.main.querySelector('h1')) }, t('skip')),
      h(
        'header',
        { class: 'topbar' },
        brand(),
        h(
          'button',
          {
            type: 'button',
            class: 'button quiet menu-button',
            'aria-expanded': this.menuOpen,
            'aria-controls': 'side',
            ref: (node) => {
              this.menu = node;
            },
            onclick: () => {
              this.menuOpen = !this.menuOpen;
              this.update();
            },
          },
          icon(this.menuOpen ? 'close' : 'menu'),
          h('span', null, t('menu')),
          !this.menuOpen && live.state.waiting > 0 && h('span', { class: 'badge' }, number(live.state.waiting), h('span', { class: 'sr' }, ' ', t('nav.waiting'))),
        ),
      ),
      h(
        'nav',
        {
          class: 'side',
          id: 'side',
          'aria-label': t('nav'),
          onkeydown: (event) => {
            if (event.key !== 'Escape' || !this.menuOpen) return;
            this.menuOpen = false;
            this.update();
            focusOn(this.menu);
          },
        },
        brand(),
        h('ul', { role: 'list' }, [...SCREENS].map(([name, { title }]) => this.link(name, title, name === screen))),
        this.water(),
      ),
      h(
        'main',
        {
          class: `content ${isSplit ? 'is-split' : ''}`,
          ref: (node) => {
            this.main = node;
          },
        },
        live.error && h('div', { class: 'banner' }, trouble(live.error)),
        h(view, { key: screen, id }),
      ),
    );
  }

  link(name, title, isHere) {
    const { waiting } = live.state;
    return h(
      'li',
      { key: name, class: name === 'agents' ? 'apart' : '' },
      h(
        'a',
        { href: linkTo(name), 'aria-current': isHere ? 'page' : null },
        icon(name),
        h('span', { class: 'nav-text' }, t(title)),
        name === 'waiting' && waiting > 0 && h('span', { class: 'badge' }, number(waiting)),
      ),
    );
  }

  /** At the bottom, like the level of the water: whether the copy is up to date. The waves only move while it works. */
  water() {
    const { on, busy, problem, last, label } = live.state.copy;
    const [sign, title, more] = !on
      ? ['warn', t('water.off'), t('water.off.more')]
      : problem
        ? ['problem', t('water.problem'), t('water.problem.more')]
        : busy
          ? ['refresh', t('water.busy'), label && say('water.place', { place: label })]
          : ['ok', t('water.fine'), last ? [label && [say('water.place', { place: label }), ' · '], since(last)] : label && say('water.place', { place: label })];
    return h(
      'a',
      { class: `water ${busy ? 'moving' : ''}`, href: linkTo(problem ? 'home' : 'settings') },
      icon(sign),
      h('span', null, h('strong', null, title), h('span', { class: 'water-more' }, more)),
    );
  }
}
