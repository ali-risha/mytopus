// The first start, step by step. There are three ways in: a new brain, the brain of another computer, or the recovery kit.

import { call, can, startWithComputer } from '../bridge.js';
import { focusOn, h, Part } from '../lib/dom.js';
import { go } from '../lib/router.js';
import { t } from '../lib/text.js';
import { say, theirs } from '../lib/theirs.js';
import { ABOUT_PAGE, Answer, button, Field, Fold, foot, icon, note, startInField, stepHead, Tick, toFirstWrong, trouble, wholePage } from '../lib/ui.js';
import { bringInWords, broughtIn, firstOptions, GENERAL, goodToKnow, Known, Plan, unaskedTick, whichArea } from './connect.js';
import { KitSteps } from './kit.js';
import { JoinStep } from './pairing.js';
import { asRequest, lookAt, noBrain, otherBrain, PlacePicker } from './place.js';
import { RecoverStep } from './recover.js';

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

/**
 * `first` is 'start', or 'join' or 'recover' for a computer that was removed, or 'again' if the brain on this computer can't
 * be opened or used, or if this computer exists twice, or 'move' if this computer leaves its brain for a new one on another
 * computer. `isLocked` says that only its key can't be read. `leave()` goes back
 * to where the person was before, and is null if they were nowhere. `renew()` begins a new brain that knows what the old one
 * knows, and is null if that one can't be read. `done()` opens the finished app.
 */
export class Setup extends Part {
  way = ['join', 'recover'].includes(this.props.first) ? this.props.first : null;
  step = this.way ? 'computer' : 'start';
  /** A part of the requests that make the new brain: the person knows that the old one is put aside then. */
  aside = ['again', 'move'].includes(this.props.first) ? { put_aside: true } : {};
  /** Something was already done for the new brain. */
  hasBegun = false;
  isBack = false;
  name = null;
  choice = null;
  kit = null;
  /** The names of computers that somebody else could have now. */
  lost = [];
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
    return wholePage(ART.get(this.step) ?? 'calm', this.look.show((look) => this.page(look)), this.progress());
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
        return this.start(look);
      case 'computer':
        return h(ComputerStep, {
          key: 'computer',
          look,
          // From the page of a computer that was removed, the person comes here at once.
          hasOld: Boolean(this.props.first),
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
        return h(Done, { key: 'done', look, lost: this.lost, connected: this.connected, notes: this.notes, brought: this.brought, done: this.props.done });
    }
  }

  start(look) {
    const { first, isLocked, leave, renew } = this.props;
    const choose = (way) => this.goTo('computer', { way });
    if (first === 'move') return move({ go: () => choose('join'), leave });
    return first === 'again' ? startAgain({ isLocked, choose, leave, renew }) : start({ look, isBack: this.isBack, choose, leave });
  }

  proof(way) {
    const { name, choice, aside } = this;
    // The password of the server and the key are not needed any more after this step.
    const next = (lost = []) => this.goTo('agents', { choice: null, kit: null, lost });
    if (way === 'new') return [stepHead(t('kit.title')), h(KitSteps, { key: 'kit', kit: this.kit, done: () => next() })];
    return h(way === 'join' ? JoinStep : RecoverStep, { key: way, name, choice, aside, back: () => this.goTo('copy'), next });
  }

  /**
   * The place was chosen. A new brain is made now and gets its place. If the place does not fit, the answer is what
   * was found there, otherwise it is null. Fails with a Problem.
   */
  async takePlace(choice) {
    const isNew = this.way === 'new';
    const { place } = choice;
    this.hasBegun = true;
    if (place) {
      const found = await lookAt(choice);
      if (found === 'unsure' || found === (isNew ? 'other' : 'empty')) return found;
    }
    if (isNew && !this.kit) {
      this.kit = (await call('setup.create', { computer_name: this.name, ...this.aside })).kit;
      this.update();
    }
    if (isNew && place) await call('copy.set', asRequest(choice));
    this.goTo('proof', { choice: isNew ? null : choice });
    return null;
  }
}

/** One of the three ways into Mytopus, a large button. */
const wayIn = (sign, title, text, onclick, kind = '') =>
  h(
    'li',
    { key: title },
    h('button', { type: 'button', class: `way ${kind}`, onclick }, icon(sign), h('span', null, h('strong', null, t(title)), h('span', { class: 'way-text' }, t(text)))),
  );

function start({ look, isBack, choose, leave }) {
  const there = look.places.find((one) => one.has_brain);
  return h(
    'div',
    { key: 'start' },
    h('h1', { tabindex: -1, focus: isBack }, t('setup.title')),
    h('p', { class: 'intro' }, t('setup.text')),
    there && note('info', say('setup.there', { place: there.label }), t('setup.there.hint')),
    h(
      'ul',
      { class: 'ways', role: 'list' },
      wayIn('plus', 'setup.new', 'setup.new.text', () => choose('new'), 'main'),
      wayIn('computers', 'setup.join', 'setup.join.text', () => choose('join')),
      wayIn('kit', 'setup.recover', 'setup.recover.text', () => choose('recover')),
    ),
    leave && foot(button(t('back'), leave)),
  );
}

/** The brain is somewhere else too, so the ways to it come first. A new one is for people who have nothing else. */
const startAgain = ({ isLocked, choose, leave, renew }) =>
  h(
    'div',
    { key: 'again' },
    stepHead(t('stopped.again'), t('setup.again.text')),
    isLocked && note('warn', t('setup.again.locked'), t('setup.again.locked.hint')),
    h(
      'ul',
      { class: 'ways', role: 'list' },
      wayIn('kit', 'setup.recover', 'setup.again.recover', () => choose('recover'), 'main'),
      wayIn('computers', 'setup.join', 'setup.join.text', () => choose('join')),
      renew ? wayIn('plus', 'renew', 'setup.again.renew', renew) : wayIn('plus', 'setup.new', 'setup.again.new', () => choose('new')),
    ),
    foot(button(t('back'), leave)),
  );

/** Somebody else can open the old brain, and there is a new one on another computer. */
const move = ({ go, leave }) =>
  h(
    'div',
    { key: 'move', class: 'stack' },
    stepHead(t('switch'), t('switch.text')),
    h('p', null, t('switch.old')),
    h('p', null, t('switch.place')),
    foot(button(t('next'), go, { kind: 'main' }), button(t('back'), leave)),
  );

class ComputerStep extends Part {
  name = this.props.name;
  wrong = null;

  view({ look, back, hasOld }) {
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
      hasOld && note('info', t('setup.old')),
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

class AgentsStep extends Part {
  rows = this.props.agents
    .filter((agent) => agent.installed)
    .map((agent) => ({ agent, plan: new Plan(this, agent.id, firstOptions(agent)), isWanted: agent.id !== GENERAL, isConnected: false, error: null }));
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
    const isLoading = this.rows.some(({ plan }) => !plan.isReady && !plan.answer.error);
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
      isWanted &&
        !isConnected &&
        !isBroken &&
        agent.can_be_unasked &&
        h('div', { class: 'agent-choice' }, unaskedTick(agent, plan.options, (options) => this.choose(row, options))),
      error && trouble(error),
      isBroken
        ? plan.view()
        : h(Fold, { label: plan.count > 0 ? t('plan.see', { n: plan.count }) : t('plan.see.any'), inside: () => h('div', null, plan.view()) }),
    );
  }

  choose(row, options) {
    row.error = null;
    row.plan.choose(options);
    this.update();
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
    const isLoaded = lists.length === agents.length && lists.every((list) => list.isLoaded);
    const isAnyNew = lists.some((list) => list.fresh.length > 0);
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
      whichArea({
        lists,
        areas,
        area: this.area,
        choose: (area) => {
          this.area = area;
          this.update();
        },
      }),
      isAnyNew || !isLoaded
        ? foot(
            button(isLoaded ? bringInWords(lists) : t('known.bring_in.any'), null, { kind: 'main', type: 'submit', disabled: !isLoaded }),
            button(t('skip.step'), () => next(null)),
          )
        : foot(button(t('next'), null, { kind: 'main', type: 'submit' })),
    );
  }

  /** Every agent whose things the person has seen is done then, also if nothing of it has a tick. */
  async go() {
    const { brought } = this;
    const lists = [...this.lists.values()].filter((list) => list.isShown);
    for (const list of lists) {
      if (list.hasDecided) continue;
      const { saved, waiting, skipped } = await list.bringIn(this.area);
      brought.saved += saved;
      brought.waiting += waiting;
      brought.skipped.push(...skipped);
    }
    this.props.next(lists.length > 0 ? brought : null);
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

  view({ look, lost, brought }) {
    return h(
      'div',
      null,
      stepHead(t('setup.done')),
      lost.length > 0 && note('warn', t('setup.done.password'), t('setup.done.password.hint', { n: lost.length })),
      h(
        'ul',
        { class: 'then', role: 'list' },
        h('li', null, icon('memory'), h('p', null, t('setup.done.save'))),
        h('li', null, icon('waiting'), h('p', null, t('setup.done.ok'))),
        h('li', null, icon('folder'), h('p', null, t('setup.done.folder'), ' ', theirs(look.brain_folder, 'span', { class: 'path' }))),
      ),
      brought && broughtIn(brought, (label, screen) => button(label, () => this.leave(screen))),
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
