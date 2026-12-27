// Agents: connect them, choose what they get, disconnect them, and bring in what they already know. Also agents that
// Mytopus does not know, and the passwords that tool connections need.

import { call, can, pickFolder } from '../bridge.js';
import { offerText } from '../lib/copy.js';
import { askFirst } from '../lib/dialog.js';
import { focusOn, h, Part } from '../lib/dom.js';
import { act } from '../lib/live.js';
import { tell } from '../lib/news.js';
import { go, goInstead, justArrived, linkTo } from '../lib/router.js';
import { backLink, gone, head, Screen } from '../lib/screen.js';
import { t } from '../lib/text.js';
import { say, theirs } from '../lib/theirs.js';
import { asWrong, button, cardLink, Field, Fold, icon, linkButton, note, nothing, programNote, since, toFirstWrong, trouble } from '../lib/ui.js';
import { bringInWords, broughtIn, firstOptions, GENERAL, goodToKnow, Known, NOTHING, optionsFor, optionTicks, Plan, whichArea } from './connect.js';
import { Secrets } from './secrets.js';

/** Connected by hand. Mytopus does not know the files of such an agent, so there is nothing to choose and to preview. */
const isOther = (agent) => agent.connected && agent.options === null && agent.folder === null;

/** The person added it with its folder. Mytopus reads what is in there, but does not know the agent. */
const isCustom = (agent) => agent.folder !== null;
const FOR_CUSTOM = ['text', 'skills'];

/** The text for the settings of an agent that the person added. */
const offer = (name, text) => offerText({ title: say('other.how.title', { agent: name }), intro: t('other.how'), text, mono: true });
const showText = async ({ id, name }) => offer(name, (await call('agents.text', { id })).text);

/** Mytopus only keeps an agent up to date after the person has looked at what it knows. */
const isUnseen = (agent) => agent.connected && !agent.reviewed && !isOther(agent);

const GROUPS = [
  { title: 'agents.connected', fits: (agent) => agent.connected },
  { title: 'agents.found', fits: (agent) => (agent.installed || isCustom(agent)) && !agent.connected },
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
          reload: () => this.agents.load(),
          forget: () => this.forget(agent),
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
        const missing = programs.filter((agent) => !agent.installed && !agent.connected && !isCustom(agent));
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
      isUnseen(agent) && h('p', { class: 'state' }, icon('info'), t('known.review')),
      id === GENERAL && h('p', { class: 'hint' }, t('agents.general')),
      isCustom(agent) && theirs(agent.folder, 'p', { class: 'path' }),
      !connected &&
        h(
          'div',
          { class: 'actions' },
          linkButton(t('agent.connect'), href, { label: t('for_one', { action: t('agent.connect'), title: name }) }),
          isCustom(agent) && this.forgetButton(agent),
        ),
    );
  }

  forgetButton(agent) {
    return button(t('other.forget'), () => this.forget(agent), { kind: 'quiet', 'aria-label': t('for_one', { action: t('other.forget'), title: agent.name }) });
  }

  other(agent) {
    return h(
      'li',
      { key: agent.id, class: 'card' },
      h('h3', null, theirs(agent.name)),
      agentState(agent),
      h(
        'div',
        { class: 'actions' },
        button(t('other.show'), () => showText(agent), { kind: 'quiet', 'aria-label': t('for_one', { action: t('other.show'), title: agent.name }) }),
        this.forgetButton(agent),
      ),
    );
  }

  async forget(agent) {
    const { id, name } = agent;
    const isGone = await askFirst({
      title: say('other.forget.title', { agent: name }),
      text: isCustom(agent) ? [t('custom.forget.text'), t('custom.forget.tools')] : [t('other.forget.text')],
      yes: t('other.forget'),
      act: () => act('agents.forget', { id }),
    });
    if (!isGone) return;
    tell(say('other.forgotten', { agent: name }));
    // Its own page is gone as well.
    if (this.props.id === id) goInstead('agents');
    await this.agents.load();
  }
}

/**
 * For agents that Mytopus does not know. There are two ways to them, and an agent can use both: a text that the person
 * puts into the settings of the agent, and the folder where the agent has its files.
 */
class AddOther extends Part {
  name = '';
  folder = '';
  wrong = { name: null, folder: null };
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
          wrong: this.wrong.name,
          maxlength: 60,
          autocomplete: 'off',
          dir: 'auto',
          oninput: (event) => {
            this.name = event.target.value;
          },
        }),
        h(Field, {
          label: t('may_be_empty', { label: t('other.folder') }),
          hint: t('other.folder.hint'),
          value: this.folder,
          wrong: this.wrong.folder,
          autocomplete: 'off',
          spellcheck: 'false',
          dir: 'ltr',
          oninput: (event) => {
            this.folder = event.target.value;
          },
          after:
            can.pickFolder &&
            button(
              t('pick_folder'),
              async () => {
                this.folder = (await pickFolder()) ?? this.folder;
                this.update();
              },
              { sign: 'folder' },
            ),
        }),
        this.problem && trouble(this.problem),
        button(t('other.go'), null, { type: 'submit', sign: 'plus' }),
      ),
    );
  }

  async go() {
    const name = this.name.trim();
    const folder = this.folder.trim() || null;
    this.wrong = { name: name ? null : t('field.empty'), folder: null };
    this.problem = null;
    let added = null;
    if (name) {
      try {
        added = await act('agents.other', { name, folder });
        this.name = '';
        this.folder = '';
      } catch (error) {
        if (error.code === 'exists') this.wrong.name = asWrong(error);
        else if (error.code === 'invalid' && folder) this.wrong.folder = asWrong(error);
        else this.problem = error;
      }
    }
    this.update();
    if (this.wrong.name || this.wrong.folder) toFirstWrong(this.node);
    if (!added) return;
    if (folder) {
      await this.props.changed();
      go('agents', added.id);
    } else {
      await offer(name, added.text);
      await this.props.changed();
    }
  }
}

const isSame = (agent, options) => optionsFor(agent).every((name) => agent.options[name] === options[name]);

class AgentPage extends Part {
  options = this.props.agent.options ?? (isCustom(this.props.agent) ? NOTHING : firstOptions(this.props.agent));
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
    return !agent.connected || agent.outdated || agent.problem !== null || !isSame(agent, this.options);
  }

  view({ agent, areas, said }) {
    const { name, connected, problem, folder } = agent;
    const custom = isCustom(agent);
    const notes = [...agent.notes, ...said];
    return h(
      'div',
      { class: 'agent-page stack' },
      h(
        'header',
        { class: 'head' },
        h('h1', { tabindex: -1, focus: justArrived() }, theirs(name)),
        connected ? agentState(agent) : h('p', { class: 'intro' }, t('agent.connect.text')),
        custom && h('p', { class: 'meta' }, h('span', null, t('custom.folder')), theirs(folder, 'span', { class: 'path' })),
      ),
      problem && programNote('problem', problem),
      isUnseen(agent) && note('info', t('known.review'), t('known.review.text'), !this.isLooking && button(t('known.review.go'), () => this.look())),
      goodToKnow(t('agent.notes'), notes),
      h('section', { class: 'card' }, custom && h('p', null, t('custom.text')), optionTicks(agent, this.options, (options) => this.choose(options), custom ? FOR_CUSTOM : undefined)),
      this.isChanged && this.change(connected, notes),
      connected && this.known(agent, areas),
      custom && this.tools(agent),
      connected && h(Fold, { label: t('agent.disconnect'), inside: () => h(Leave, { agent, changed: this.props.changed }) }),
      custom && !connected && h('div', { class: 'actions' }, button(t('other.forget'), () => this.props.forget(), { kind: 'quiet' })),
    );
  }

  /** An agent with a folder can use the tools of Mytopus too, if the person puts the text into its settings. */
  tools(agent) {
    return h(
      'section',
      null,
      h('h2', null, t('custom.tools')),
      h('p', null, t('custom.tools.text')),
      button(t('other.show'), () => showText(agent)),
    );
  }

  /** From the note at the top of the page to what the agent knows. */
  look() {
    this.isLooking = true;
    this.update();
    focusOn(this.title);
    this.title.scrollIntoView({ block: 'start' });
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
    const lists = this.list?.isOpen && this.list.isShown ? [this.list] : [];
    // Without anything new there is only something to say once, so that Mytopus begins to look by itself.
    const isOpen = (list) => !list.hasDecided && (!agent.reviewed || list.fresh.some((one) => !one.left));
    const canGoOn = lists.some((list) => list.keys.length > 0 || isOpen(list));
    return h(
      'section',
      null,
      h(
        'h2',
        {
          tabindex: -1,
          ref: (node) => {
            this.title = node;
          },
        },
        t('known.title'),
      ),
      h('p', null, t('known.text')),
      h('div', { class: 'few', role: 'status' }, this.brought && broughtIn(this.brought, (label, screen) => linkButton(label, linkTo(screen)))),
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
      whichArea({
        lists,
        areas,
        area: this.area,
        choose: (area) => {
          this.area = area;
          this.update();
        },
      }),
      canGoOn && button(bringInWords(lists), () => this.bringIn()),
    );
  }

  async bringIn() {
    this.brought = await this.list.bringIn(this.area);
    this.update();
    // Now the agent counts as looked at.
    await this.props.reload();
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
