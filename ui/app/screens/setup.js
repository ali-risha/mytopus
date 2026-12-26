// The first start, step by step. There are three ways in: a new brain, the brain of another computer, or the recovery kit.

import { call, can, startWithComputer } from '../bridge.js';
import { focusOn, h, Part } from '../lib/dom.js';
import { go } from '../lib/router.js';
import { t, visible } from '../lib/text.js';
import { say, theirs } from '../lib/theirs.js';
import { ABOUT_PAGE, Answer, asWrong, brand, button, drawing, Field, Fold, icon, loading, note, startInField, Tick, toFirstWrong, trouble } from '../lib/ui.js';
import { broughtIn, EVERYTHING, GENERAL, goodToKnow, Known, Plan } from './connect.js';
import { KeyField, KitSteps } from './kit.js';
import { asRequest, lookAt, noBrain, otherBrain, PlacePicker } from './place.js';

const STEPS = ['computer', 'copy', 'proof', 'agents', 'known', 'done'];
const STEP_NAMES = new Map([
  ['computer', 'setup.step.computer'],
  ['copy', 'setup.step.copy'],
  ['agents', 'setup.step.agents'],
  ['known', 'setup.step.known'],
  ['done', 'setup.step.done'],
]);
// The third step is different for each way.
const PROOFS = new Map([
  ['new', 'setup.step.kit'],
  ['join', 'setup.step.code'],
  ['recover', 'setup.step.key'],
]);
const ART = new Map([
  ['start', 'hello'],
  ['proof', 'asking'],
  ['done', 'hello'],
]);

const LONGEST_NAME = 60;
const CODE_LETTERS = 25;
const CODE_LOOKS_LIKE = 'XXXXX-XXXXX-XXXXX-XXXXX-XXXXX';
const ASK_AGAIN = 2_000;

/**
 * The title of a step. It takes the focus when the step opens, so that a screen reader starts there. A step with only one
 * field does that itself, see startInField().
 */
const stepHead = (title, text, focus = true) => [
  h('h1', { tabindex: -1, id: 'page-title', focus, key: 'title' }, title),
  text && h('p', { class: 'intro', id: 'page-intro', key: 'intro' }, text),
];
const foot = (...buttons) => h('div', { class: 'step-foot' }, buttons);

/** `first` is 'start', or 'join' for a computer that was removed. `done()` opens the finished app. */
export class Setup extends Part {
  step = this.props.first === 'join' ? 'computer' : 'start';
  way = this.props.first === 'join' ? 'join' : null;
  isBack = false;
  name = null;
  choice = null;
  kit = null;
  connected = [];
  notes = new Map();
  brought = null;
  look = new Answer(this, () => call('setup.look'));

  opened() {
    document.title = t('app.title', { screen: t('setup'), app: t('app.name') });
    this.look.load();
  }

  goTo(step, more = {}) {
    Object.assign(this, more, { step });
    window.scrollTo(0, 0);
    this.update();
  }

  view() {
    return h(
      'div',
      { class: 'setup' },
      h(
        'header',
        { class: 'setup-side' },
        brand(),
        this.progress(),
        drawing(ART.get(this.step) ?? 'calm', 'setup-art'),
        h('div', { class: 'setup-sea', 'aria-hidden': 'true' }),
      ),
      h('main', { class: 'setup-main' }, this.look.show((look) => this.page(look))),
    );
  }

  progress() {
    const now = STEPS.indexOf(this.step);
    if (now < 0) return null;
    return h(
      'ol',
      { class: 'steps', role: 'list', 'aria-label': t('setup.steps') },
      STEPS.map((step, index) =>
        h(
          'li',
          { key: step, class: index < now ? 'is-done' : '', 'aria-current': index === now ? 'step' : null },
          h('span', { class: 'step-sign', 'aria-hidden': 'true' }, index < now ? icon('check') : index + 1),
          h('span', null, t(STEP_NAMES.get(step) ?? PROOFS.get(this.way)), index < now && h('span', { class: 'sr' }, ' ', t('setup.step.is_done'))),
        ),
      ),
    );
  }

  page(look) {
    const { way } = this;
    switch (this.step) {
      case 'start':
        return h(Start, { key: 'start', look, isBack: this.isBack, choose: (chosen) => this.goTo('computer', { way: chosen }) });
      case 'computer':
        return h(ComputerStep, {
          key: 'computer',
          look,
          name: this.name ?? look.computer_name,
          back: () => this.goTo('start', { isBack: true }),
          next: (name) => this.goTo('copy', { name }),
        });
      case 'copy':
        return h(CopyStep, {
          key: `copy ${way}`,
          way,
          places: look.places,
          start: this.choice?.place,
          // The brain already has its name when only its place is still missing.
          back: this.kit ? null : () => this.goTo('computer'),
          join: (choice) => this.goTo('copy', { way: 'join', choice }),
          next: (choice) => this.takePlace(choice),
        });
      case 'proof':
        return this.proof(way);
      case 'agents':
        return h(AgentsStep, {
          key: 'agents',
          agents: look.agents,
          next: (connected, notes) => this.goTo(connected.length > 0 ? 'known' : 'done', { connected, notes }),
        });
      case 'known':
        return h(KnownStep, { key: 'known', agents: this.connected, next: (brought) => this.goTo('done', { brought }) });
      default:
        return h(Done, { key: 'done', look, connected: this.connected, notes: this.notes, brought: this.brought, done: this.props.done });
    }
  }

  proof(way) {
    const { name, choice } = this;
    // The password of the server and the key are not needed any more after this step.
    const next = () => this.goTo('agents', { choice: null, kit: null });
    if (way === 'new') return [stepHead(t('kit.title')), h(KitSteps, { key: 'kit', kit: this.kit, done: next })];
    return h(way === 'join' ? CodeStep : KeyStep, { key: way, name, choice, back: () => this.goTo('copy'), next });
  }

  /**
   * The place was chosen. A new brain is made now and gets its place. If the place does not fit, the answer is what
   * was found there, otherwise it is null. Fails with a Problem.
   */
  async takePlace(choice) {
    const isNew = this.way === 'new';
    const { place } = choice;
    if (place) {
      const found = await lookAt(choice);
      if (found === 'unsure' || found === (isNew ? 'other' : 'empty')) return found;
    }
    if (isNew && !this.kit) {
      this.kit = (await call('setup.create', { computer_name: this.name })).kit;
      this.update();
    }
    if (isNew && place) await call('copy.set', asRequest(choice));
    this.goTo('proof', { choice: isNew ? null : choice });
    return null;
  }
}

class Start extends Part {
  view({ look, isBack, choose }) {
    const there = look.places.find((one) => one.has_brain);
    return h(
      'div',
      null,
      h('h1', { tabindex: -1, focus: isBack }, t('setup.title')),
      h('p', { class: 'intro' }, t('setup.text')),
      there && note('info', say('setup.there', { place: there.label }), t('setup.there.hint')),
      h(
        'ul',
        { class: 'ways', role: 'list' },
        this.way('plus', 'setup.new', 'setup.new.text', () => choose('new'), 'main'),
        this.way('computers', 'setup.join', 'setup.join.text', () => choose('join')),
        this.way('kit', 'setup.recover', 'setup.recover.text', () => choose('recover')),
      ),
    );
  }

  way(sign, title, text, onclick, kind = '') {
    return h(
      'li',
      { key: title },
      h('button', { type: 'button', class: `way ${kind}`, onclick }, icon(sign), h('span', null, h('strong', null, t(title)), h('span', { class: 'way-text' }, t(text)))),
    );
  }
}

class ComputerStep extends Part {
  name = this.props.name;
  wrong = null;

  view({ look, back }) {
    return h(
      'form',
      {
        onsubmit: () => this.go(),
        ref: (node) => {
          this.node = node;
          startInField(node);
        },
      },
      stepHead(t('setup.computer'), t('setup.computer.text'), false),
      h(Field, {
        label: t('setup.computer.name'),
        about: ABOUT_PAGE,
        value: this.name,
        wrong: this.wrong,
        maxlength: LONGEST_NAME,
        autocomplete: 'off',
        dir: 'auto',
        oninput: (event) => {
          this.name = event.target.value;
        },
      }),
      look.keychain === 'file' && note('info', t('setup.no_keychain'), t('setup.no_keychain.hint')),
      foot(button(t('next'), null, { kind: 'main', type: 'submit' }), button(t('back'), back)),
    );
  }

  go() {
    const name = this.name.trim();
    if (name) {
      this.props.next(name);
      return;
    }
    this.wrong = t('field.empty');
    this.update();
    toFirstWrong(this.node);
  }
}

class CopyStep extends Part {
  problem = null;
  found = null;
  choice = null;

  view({ way, places, start, back, join }) {
    const isNew = way === 'new';
    const isMissing = !isNew && !places.some((one) => one.has_brain);
    return h(
      'form',
      { onsubmit: () => this.go() },
      stepHead(t(isNew ? 'setup.copy' : 'setup.copy.brain'), t(isNew ? 'setup.copy.text' : 'setup.copy.brain.text')),
      isMissing && note('info', t('setup.copy.missing'), t('setup.copy.missing.hint')),
      h(PlacePicker, {
        ref: (picker) => {
          this.picker = picker;
        },
        places,
        start,
        wants: isNew ? 'empty' : 'brain',
        legend: t('place'),
        changed: () => this.clear(),
      }),
      this.found === 'other' && otherBrain(button(t('setup.join.instead'), () => join(this.choice))),
      this.found === 'empty' && noBrain(),
      this.problem && trouble(this.problem),
      foot(button(t('next'), null, { kind: 'main', type: 'submit' }), back && button(t('back'), back)),
    );
  }

  clear() {
    this.problem = null;
    this.found = null;
    this.update();
  }

  async go() {
    this.clear();
    this.choice = this.picker.take();
    if (!this.choice) return;
    try {
      this.found = await this.props.next(this.choice);
    } catch (error) {
      this.problem = error;
    }
    this.update();
  }
}

/** The code from another computer. O, I and L are not used in codes, because they look like 0 and 1. */
const lettersOf = (code) => code.toUpperCase().replace(/O/g, '0').replace(/[IL]/g, '1').replace(/[^0-9A-Z]/g, '');

class CodeStep extends Part {
  code = '';
  wrong = null;
  problem = null;
  isWaiting = false;
  ended = null;

  closed() {
    clearTimeout(this.timer);
  }

  view({ back }) {
    return h('div', null, this.isWaiting ? this.wait() : this.type(back));
  }

  wait() {
    return h(
      'div',
      { key: 'wait' },
      stepHead(t('setup.wait'), t('setup.wait.text')),
      loading(t('setup.wait.now')),
      this.problem && trouble(this.problem),
      foot(button(t('cancel'), () => this.stop(null))),
    );
  }

  type(back) {
    return h(
      'form',
      {
        key: 'type',
        onsubmit: () => this.go(),
        ref: (node) => {
          this.node = node;
          startInField(node);
        },
      },
      stepHead(t('setup.code'), t('setup.code.text'), false),
      this.ended && h('div', { id: 'code-ended' }, note('warn', t(this.ended === 'refused' ? 'setup.code.refused' : 'setup.code.expired'), t('setup.code.again'))),
      h(Field, {
        label: t('setup.code.label'),
        about: this.ended ? 'code-ended' : ABOUT_PAGE,
        className: 'code',
        value: this.code,
        wrong: this.wrong,
        placeholder: CODE_LOOKS_LIKE,
        autocomplete: 'off',
        autocapitalize: 'characters',
        spellcheck: 'false',
        dir: 'ltr',
        oninput: (event) => {
          this.code = event.target.value;
        },
      }),
      this.problem && trouble(this.problem),
      foot(button(t('next'), null, { kind: 'main', type: 'submit' }), button(t('back'), back)),
    );
  }

  async go() {
    const letters = lettersOf(this.code);
    const { name, choice } = this.props;
    this.ended = null;
    this.problem = null;
    this.wrong = letters.length === CODE_LETTERS ? null : t('setup.code.length', { n: letters.length });
    if (!this.wrong) {
      try {
        await call('setup.join_start', { code: letters.match(/.{5}/g).join('-'), ...asRequest(choice), computer_name: name });
        this.code = '';
        this.isWaiting = true;
        this.askLater();
      } catch (error) {
        if (error.code === 'wrong') this.wrong = asWrong(error);
        else this.problem = error;
      }
    }
    this.update();
    if (this.wrong) toFirstWrong(this.node);
  }

  askLater() {
    this.timer = setTimeout(() => this.ask(), ASK_AGAIN);
  }

  async ask() {
    let state = 'waiting';
    try {
      ({ state } = await call('setup.join_status'));
      this.problem = null;
    } catch (error) {
      this.problem = error;
    }
    if (!this.isOpen || !this.isWaiting) return;
    if (state === 'ready') {
      this.props.next();
    } else if (state === 'waiting') {
      this.update();
      this.askLater();
    } else {
      this.stop(state);
    }
  }

  stop(ended) {
    clearTimeout(this.timer);
    this.isWaiting = false;
    this.ended = ended;
    this.problem = null;
    this.update();
  }
}

class KeyStep extends Part {
  problem = null;

  view({ back }) {
    return h(
      'form',
      { onsubmit: () => this.go(), ref: startInField },
      stepHead(t('setup.key'), t('setup.key.text'), false),
      h(KeyField, {
        about: ABOUT_PAGE,
        ref: (field) => {
          this.field = field;
        },
      }),
      this.problem && trouble(this.problem),
      foot(button(t('next'), null, { kind: 'main', type: 'submit' }), button(t('back'), back)),
    );
  }

  async go() {
    const key = this.field.take();
    if (!key) return;
    const { name, choice, next } = this.props;
    this.problem = null;
    try {
      await call('setup.recover', { key, ...asRequest(choice), computer_name: name });
      next();
    } catch (error) {
      if (error.code === 'wrong') this.field.fail(error);
      else this.problem = error;
      this.update();
    }
  }
}

class AgentsStep extends Part {
  rows = this.props.agents
    .filter((agent) => agent.installed)
    .map((agent) => ({ agent, plan: new Plan(this, agent.id, EVERYTHING), isWanted: agent.id !== GENERAL, isConnected: false, error: null }));
  /** What the program said after connecting an agent, by the id of the agent. */
  notes = new Map();

  opened() {
    for (const { plan } of this.rows) plan.load();
  }

  /** What the main button would connect. */
  get next() {
    return this.rows.filter((row) => row.isWanted && !row.isConnected && row.plan.isReady);
  }

  view({ agents }) {
    const missing = agents.filter((agent) => !agent.installed && agent.id !== GENERAL);
    const isLoading = this.rows.some(({ plan }) => plan.answer.data === undefined && !plan.answer.error);
    const count = this.next.length;
    if (this.rows.length === 0) {
      return h('div', null, stepHead(t('setup.agents'), t('setup.agents.none')), foot(button(t('next'), () => this.finish(), { kind: 'main' })));
    }
    return h(
      'form',
      { onsubmit: () => this.go() },
      stepHead(t('setup.agents'), t('setup.agents.text')),
      h('ul', { class: 'agent-rows', role: 'list' }, this.rows.map((row) => this.row(row))),
      missing.length > 0 && h('p', { class: 'hint' }, t('setup.agents.missing'), ' ', missing.map(({ name }, index) => [index > 0 && ', ', theirs(name)])),
      count > 0 || isLoading
        ? foot(
            button(isLoading ? t('agent.connect') : t('setup.agents.connect', { n: count }), null, { kind: 'main', type: 'submit', disabled: isLoading }),
            button(t('not_now'), () => this.finish()),
          )
        : foot(button(t('next'), () => this.finish(), { kind: 'main' })),
    );
  }

  row(row) {
    const { agent, plan, isWanted, isConnected, error } = row;
    const isBroken = plan.answer.error !== null;
    return h(
      'li',
      { key: agent.id, class: 'card' },
      isConnected
        ? h('p', { class: 'connected' }, icon('ok'), theirs(agent.name), ' ', h('span', { class: 'flag calm' }, t('agent.is_connected')))
        : h(Tick, {
            label: theirs(agent.name),
            hint: agent.id === GENERAL && t('agents.general'),
            checked: isWanted && !isBroken,
            disabled: isBroken,
            onchange: () => {
              row.isWanted = !isWanted;
              row.error = null;
              this.update();
            },
          }),
      error && trouble(error),
      isBroken
        ? plan.view()
        : h(Fold, { label: plan.count > 0 ? t('plan.see', { n: plan.count }) : t('plan.see.any'), inside: () => h('div', null, plan.view()) }),
    );
  }

  async go() {
    for (const row of this.next) {
      try {
        const { notes } = await row.plan.carryOut();
        this.notes.set(row.agent.id, notes);
        row.isConnected = true;
        row.error = null;
      } catch (error) {
        row.error = error;
      }
      this.update();
    }
    if (this.rows.every((row) => row.error === null)) this.finish();
  }

  finish() {
    this.props.next(
      this.rows.filter((row) => row.isConnected).map((row) => row.agent),
      this.notes,
    );
  }
}

class KnownStep extends Part {
  lists = new Map();
  brought = { saved: 0, waiting: 0, skipped: [] };
  area = 'personal';
  areas = new Answer(this, () => call('areas.list'));

  opened() {
    this.areas.load();
  }

  view({ agents, next }) {
    const lists = [...this.lists.values()];
    const count = lists.reduce((sum, list) => sum + list.keys.length, 0);
    const isLoaded = lists.length === agents.length && lists.every((list) => list.isLoaded);
    const areas = this.areas.data?.areas ?? [];
    return h(
      'form',
      { onsubmit: () => this.go() },
      stepHead(t('setup.known'), t('setup.known.text')),
      agents.map((agent) =>
        h(Known, {
          key: agent.id,
          id: agent.id,
          name: agent.name,
          changed: () => this.update(),
          ref: (list) => {
            this.lists.set(agent.id, list);
          },
        }),
      ),
      count > 0 &&
        areas.length > 1 &&
        h(Field, {
          label: t('known.area'),
          tag: 'select',
          value: this.area,
          options: areas.map((area) => ({ value: area.id, label: visible(area.title) })),
          onchange: (event) => {
            this.area = event.target.value;
          },
        }),
      count > 0 || !isLoaded
        ? foot(
            button(isLoaded ? t('known.bring_in', { n: count }) : t('known.bring_in.any'), null, { kind: 'main', type: 'submit', disabled: !isLoaded }),
            button(t('skip.step'), () => next(null)),
          )
        : foot(button(t('next'), () => next(null), { kind: 'main' })),
    );
  }

  async go() {
    const { brought } = this;
    for (const list of this.lists.values()) {
      if (list.keys.length === 0) continue;
      const { saved, waiting, skipped } = await list.bringIn(this.area);
      brought.saved += saved;
      brought.waiting += waiting;
      brought.skipped.push(...skipped);
    }
    this.props.next(brought);
  }
}

class Done extends Part {
  starts = null;
  /** The list has more to say about each agent, for example that it has to be started again. */
  agents = new Answer(this, () => call('agents.list'));

  opened() {
    if (this.props.connected.length > 0) this.agents.load();
    if (can.startWithComputer) this.lookAtStart();
  }

  async lookAtStart() {
    try {
      this.starts = await startWithComputer();
    } catch {
      // Then the question is just not there. It is in the settings too.
    }
    this.update();
  }

  /** What the program says about the agents that were connected. Most of them need nothing more. */
  aboutAgents() {
    const listed = this.agents.data?.agents ?? [];
    return this.props.connected.map(({ id, name }) => {
      const texts = [...(listed.find((one) => one.id === id)?.notes ?? []), ...(this.props.notes.get(id) ?? [])];
      return texts.length > 0 && h('div', { key: id }, goodToKnow(theirs(name), texts));
    });
  }

  /** Into the finished app. */
  leave(screen = 'home') {
    go(screen);
    const isDone = this.props.done();
    focusOn(document.querySelector('main h1'));
    return isDone;
  }

  view({ look, brought }) {
    return h(
      'div',
      null,
      stepHead(t('setup.done')),
      h(
        'ul',
        { class: 'then', role: 'list' },
        h('li', null, icon('memory'), h('p', null, t('setup.done.save'))),
        h('li', null, icon('waiting'), h('p', null, t('setup.done.ok'))),
        h('li', null, icon('folder'), h('p', null, t('setup.done.folder'), ' ', theirs(look.brain_folder, 'span', { class: 'path' }))),
      ),
      brought && broughtIn(brought, (label) => button(label, () => this.leave('waiting'))),
      this.aboutAgents(),
      this.starts !== null &&
        h(Tick, {
          label: t('start_with_computer'),
          hint: t('start_with_computer.hint'),
          checked: this.starts,
          onchange: async (event) => {
            this.starts = await startWithComputer(event.target.checked);
            this.update();
          },
        }),
      foot(button(t('setup.open'), () => this.leave(), { kind: 'main' })),
    );
  }
}
