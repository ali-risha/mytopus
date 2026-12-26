// Agents: connect them, choose what they get, disconnect them, and bring in what they already know. Also agents that
// Mytopus does not know, and the passwords that tool connections need.

import { call } from '../bridge.js';
import { offerText } from '../lib/copy.js';
import { askFirst } from '../lib/dialog.js';
import { focusOn, h, Part } from '../lib/dom.js';
import { act } from '../lib/live.js';
import { tell } from '../lib/news.js';
import { justArrived, linkTo } from '../lib/router.js';
import { backLink, gone, head, Screen } from '../lib/screen.js';
import { t, visible } from '../lib/text.js';
import { say, theirs } from '../lib/theirs.js';
import { asWrong, button, cardLink, Field, Fold, icon, linkButton, note, nothing, programNote, since, toFirstWrong, trouble } from '../lib/ui.js';
import { EVERYTHING, GENERAL, goodToKnow, Known, leftOut, optionTicks, Plan } from './connect.js';
import { Secrets } from './secrets.js';

/** Connected by hand. Mytopus does not know the files of such an agent, so there is nothing to choose and to preview. */
const isOther = (agent) => agent.connected && agent.options === null;

const GROUPS = [
  { title: 'agents.connected', fits: (agent) => agent.connected },
  { title: 'agents.found', fits: (agent) => agent.installed && !agent.connected },
];

/** One line: whether it is connected, and when it was used. */
function agentState(agent) {
  const { connected, last_used: used } = agent;
  const words = !connected ? 'agent.not_connected' : isOther(agent) ? 'other.state' : 'agent.is_connected';
  return h(
    'p',
    { class: 'meta' },
    h('span', { class: 'state' }, connected && icon('ok'), t(words)),
    connected && h('span', null, used === null ? t('agent.never_used') : [t('agent.used'), ' ', since(used)]),
  );
}

export class Agents extends Screen {
  agents = this.ask(() => call('agents.list'));
  areas = this.ask(() => call('areas.list'));
  secrets = this.ask(() => call('secrets.list'));
  /** What the program said after connecting an agent, by the id of the agent. */
  notes = new Map();

  view({ id }) {
    const isOnlyInList = this.agents.data?.agents.some((agent) => agent.id === id && isOther(agent));
    return h('div', { class: 'screen narrow' }, id && !isOnlyInList ? this.one(id) : this.all());
  }

  one(id) {
    return [
      backLink(linkTo('agents'), t('nav.agents')),
      this.agents.show(({ agents }) => {
        const agent = agents.find((one) => one.id === id);
        if (!agent) return gone(t('agents.unknown'));
        return h(AgentPage, {
          key: `${id} ${agent.connected}`,
          agent,
          said: this.notes.get(id) ?? [],
          areas: this.areas.data?.areas ?? [],
          changed: (notes) => this.changed(id, notes),
        });
      }),
    ];
  }

  async changed(id, notes) {
    this.notes.set(id, notes);
    await this.refresh();
    focusOn(document.querySelector('main h1'));
  }

  all() {
    return [
      head(t('agents.title'), { intro: t('agents.intro') }),
      this.agents.show(({ agents }) => {
        const general = agents.find((agent) => agent.id === GENERAL && !agent.connected);
        const programs = agents.filter((agent) => agent !== general);
        const missing = programs.filter((agent) => !agent.installed && !agent.connected);
        return [
          programs.length === missing.length && nothing(t('agents.none'), t('agents.none.text')),
          GROUPS.map(({ title, fits }) => {
            const some = programs.filter(fits);
            return (
              some.length > 0 &&
              h('section', { key: title }, h('h2', null, t(title)), h('ul', { class: 'cards', role: 'list' }, some.map((agent) => (isOther(agent) ? this.other(agent) : this.card(agent)))))
            );
          }),
          this.missing(missing),
          h(AddOther, { changed: () => this.agents.load() }),
          general && h('ul', { class: 'cards', role: 'list' }, this.card(general)),
        ];
      }),
      this.secrets.show(({ secrets }) => secrets.length > 0 && h(Secrets, { secrets, changed: () => this.secrets.load() })),
    ];
  }

  missing(agents) {
    return (
      agents.length > 0 &&
      h(Fold, { label: t('agents.missing', { n: agents.length }), inside: () => h('ul', { class: 'names' }, agents.map(({ id, name }) => h('li', { key: id }, theirs(name)))) })
    );
  }

  card(agent) {
    const { id, name, connected, outdated, problem } = agent;
    const href = linkTo('agents', id);
    return h(
      'li',
      { key: id, class: `card ${connected ? 'opens' : ''}` },
      connected ? cardLink(theirs(name, 'span'), href) : h('h3', null, theirs(name)),
      agentState(agent),
      problem ? programNote('problem', problem) : outdated && h('p', { class: 'state' }, icon('warn'), t('agent.outdated')),
      id === GENERAL && h('p', { class: 'hint' }, t('agents.general')),
      !connected && linkButton(t('agent.connect'), href, { label: t('for_one', { action: t('agent.connect'), title: name }) }),
    );
  }

  other(agent) {
    const { id, name } = agent;
    return h(
      'li',
      { key: id, class: 'card' },
      h('h3', null, theirs(name)),
      agentState(agent),
      button(t('other.forget'), () => this.forget(agent), { kind: 'quiet', 'aria-label': t('for_one', { action: t('other.forget'), title: name }) }),
    );
  }

  async forget({ id, name }) {
    const isGone = await askFirst({
      title: say('other.forget.title', { agent: name }),
      text: [t('other.forget.text')],
      yes: t('other.forget'),
      act: () => act('agents.forget', { id }),
    });
    if (!isGone) return;
    tell(say('other.forgotten', { agent: name }));
    await this.agents.load();
  }
}

/** For agents that Mytopus does not know: a text that the person puts into the settings of the agent. */
class AddOther extends Part {
  name = '';
  wrong = null;
  problem = null;

  view() {
    return h(
      'section',
      { class: 'card' },
      h('h2', null, t('other.title')),
      h('p', null, t('other.text')),
      h(
        'form',
        {
          onsubmit: () => this.go(),
          ref: (node) => {
            this.node = node;
          },
        },
        h(Field, {
          label: t('other.name'),
          value: this.name,
          wrong: this.wrong,
          maxlength: 60,
          autocomplete: 'off',
          dir: 'auto',
          oninput: (event) => {
            this.name = event.target.value;
          },
          after: button(t('other.go'), null, { type: 'submit' }),
        }),
        this.problem && trouble(this.problem),
      ),
    );
  }

  async go() {
    const name = this.name.trim();
    this.wrong = name ? null : t('field.empty');
    this.problem = null;
    let text = null;
    if (name) {
      try {
        ({ text } = await act('agents.other', { name }));
        this.name = '';
      } catch (error) {
        if (error.code === 'exists') this.wrong = asWrong(error);
        else this.problem = error;
      }
    }
    this.update();
    if (this.wrong) toFirstWrong(this.node);
    if (text === null) return;
    await offerText({ title: say('other.how.title', { agent: name }), intro: t('other.how'), text, mono: true });
    await this.props.changed();
  }
}

const isSame = (one, other) => Object.keys(EVERYTHING).every((name) => one[name] === other[name]);

class AgentPage extends Part {
  options = this.props.agent.options ?? EVERYTHING;
  plan = new Plan(this, this.props.agent.id, this.options);
  error = null;
  brought = null;
  area = 'personal';
  isLooking = false;

  opened() {
    this.plan.load();
  }

  /** Whether there is something to write into the files of the agent. */
  get isChanged() {
    const { agent } = this.props;
    return !agent.connected || agent.outdated || agent.problem !== null || !isSame(this.options, agent.options);
  }

  view({ agent, areas, said }) {
    const { name, connected, problem } = agent;
    const notes = [...agent.notes, ...said];
    return h(
      'div',
      { class: 'agent-page stack' },
      h(
        'header',
        { class: 'head' },
        h('h1', { tabindex: -1, focus: justArrived() }, theirs(name)),
        connected ? agentState(agent) : h('p', { class: 'intro' }, t('agent.connect.text')),
      ),
      problem && programNote('problem', problem),
      goodToKnow(t('agent.notes'), notes),
      h('section', { class: 'card' }, optionTicks(this.options, (options) => this.choose(options))),
      this.isChanged && this.change(connected, notes),
      connected && this.known(agent, areas),
      connected && h(Fold, { label: t('agent.disconnect'), inside: () => h(Leave, { agent, changed: this.props.changed }) }),
    );
  }

  change(connected, notes) {
    const { plan } = this;
    return h(
      'section',
      { class: 'agent-change' },
      h('h2', null, t(connected ? 'plan.title.again' : 'plan.title')),
      h('p', { class: 'hint' }, t('plan.text')),
      this.error && trouble(this.error),
      plan.view(notes),
      h('div', { class: 'step-foot' }, button(t(connected ? 'agent.save' : 'agent.connect'), () => this.connect(), { kind: 'main', disabled: !plan.isReady })),
    );
  }

  choose(options) {
    this.options = options;
    this.error = null;
    const isLoaded = this.plan.choose(options);
    // Until the new changes are here, there is nothing to say yes to.
    this.update();
    return isLoaded;
  }

  async connect() {
    const { agent, changed } = this.props;
    let notes;
    try {
      ({ notes } = await this.plan.carryOut());
    } catch (error) {
      this.error = error;
      this.update();
      return;
    }
    this.error = null;
    tell(agent.connected ? say('saved', { title: agent.name }) : say('agent.connect.done', { agent: agent.name }));
    await changed(notes);
  }

  known(agent, areas) {
    const { list } = this;
    const count = list?.isOpen ? list.keys.length : 0;
    return h(
      'section',
      null,
      h('h2', null, t('known.title')),
      h('p', null, t('known.text')),
      this.brought && note('ok', t('known.done', { n: this.brought.saved }), leftOut(this.brought.skipped)),
      !this.isLooking &&
        button(t('known.look'), () => {
          this.isLooking = true;
          this.update();
        }, { sign: 'search' }),
      this.isLooking &&
        h(Known, {
          id: agent.id,
          changed: () => this.update(),
          ref: (known) => {
            this.list = known;
          },
        }),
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
      count > 0 &&
        button(t('known.bring_in', { n: count }), async () => {
          this.brought = await list.bringIn(this.area);
          this.update();
        }),
    );
  }
}

/** Take everything away from the files of an agent again. */
class Leave extends Part {
  plan = new Plan(this, this.props.agent.id);
  error = null;

  opened() {
    this.plan.load();
  }

  view() {
    return h(
      'div',
      { class: 'stack' },
      h('p', null, t('agent.disconnect.text')),
      this.error && trouble(this.error),
      this.plan.view(),
      h('div', { class: 'actions' }, button(t('agent.disconnect.yes'), () => this.leave(), { kind: 'danger', disabled: !this.plan.isReady })),
    );
  }

  async leave() {
    const { agent, changed } = this.props;
    let notes;
    try {
      ({ notes } = await this.plan.carryOut());
    } catch (error) {
      this.error = error;
      this.update();
      return;
    }
    tell(say('agent.disconnect.done', { agent: agent.name }));
    await changed(notes);
  }
}
