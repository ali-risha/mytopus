// Areas: which agents may see what, whether chats are kept, and which folders belong to an area.

import { call, can, pickFolder } from '../bridge.js';
import { openDialog } from '../lib/dialog.js';
import { h, Part } from '../lib/dom.js';
import { act } from '../lib/live.js';
import { tell } from '../lib/news.js';
import { goInstead, justArrived, linkTo } from '../lib/router.js';
import { backLink, head, Screen } from '../lib/screen.js';
import { t, visible } from '../lib/text.js';
import { askToLeave, keepSafe } from '../lib/textbox.js';
import { say, theirs, withBoxes } from '../lib/theirs.js';
import { button, cardLink, Field, Fold, icon, linkButton, newId, note, Tick, toFirstWrong, trouble } from '../lib/ui.js';
import { agentName, kindCount } from '../lib/words.js';

// Not a name that an area can have.
const NEW = '~new';
const MANY_FOLDERS = 5;

const CHATS = [
  ['nothing', 'areas.chats.nothing', 'areas.chats.nothing.hint'],
  ['summaries', 'areas.chats.summaries', 'areas.chats.summaries.hint'],
  ['full', 'areas.chats.full', 'areas.chats.full.hint'],
];
const chatWords = (chats) => t(CHATS.find(([name]) => name === chats)?.[1] ?? 'areas.chats.nothing');

export class Areas extends Screen {
  areas = this.ask(() => call('areas.list'));
  agents = this.ask(() => call('agents.list'));

  view({ id }) {
    return h('div', { class: 'screen narrow' }, this.areas.show(({ areas }) => (id ? this.one(areas, id) : this.all(areas))));
  }

  one(areas, id) {
    const area = areas.find((one) => one.id === id);
    const agents = this.agents.data?.agents;
    return [
      backLink(linkTo('areas'), t('nav.areas')),
      !area && id !== NEW ? note('problem', t('areas.unknown')) : agents && h(AreaForm, { key: id, area, areas, agents }),
    ];
  }

  all(areas) {
    return [
      head(t('areas.title'), { intro: t('areas.intro'), action: linkButton(t('areas.new'), linkTo('areas', NEW), { kind: 'main', sign: 'plus' }) }),
      h('ul', { class: 'cards', role: 'list' }, areas.map((area) => this.card(area))),
    ];
  }

  card(area) {
    const counts = Object.entries(area.counts).filter(([, n]) => n > 0);
    return h(
      'li',
      { key: area.id, class: 'card opens' },
      cardLink(theirs(area.title, 'span'), linkTo('areas', area.id)),
      h('p', { class: 'meta' }, counts.length === 0 ? t('areas.empty') : counts.map(([kind, n]) => h('span', { key: kind }, kindCount(kind, n)))),
      h(
        'dl',
        { class: 'facts' },
        h('div', null, h('dt', null, t('areas.who')), h('dd', null, this.who(area))),
        h('div', null, h('dt', null, t('areas.chats')), h('dd', null, chatWords(area.chats))),
        area.folders.length > 0 && h('div', null, h('dt', null, t('areas.folders')), h('dd', null, this.folders(area.folders))),
      ),
    );
  }

  who({ all_agents: all, agents }) {
    if (all) return t('areas.who.all');
    if (agents.length === 0) return t('areas.who.none');
    return agents.map((id, index) => [index > 0 && ', ', theirs(agentName(this.agents.data?.agents, id))]);
  }

  folders(folders) {
    const rest = folders.length - MANY_FOLDERS;
    return [
      folders.slice(0, MANY_FOLDERS).map((path, index) => h('span', { key: index, class: 'path-line' }, theirs(path, 'span', { class: 'path' }))),
      rest > 0 && t('and_more', { n: rest }),
    ];
  }
}

/** Everything about one area. `area` is undefined for a new one. */
class AreaForm extends Part {
  who = newId();
  chats = newId();
  wrong = null;
  problem = null;
  folder = '';

  constructor(props) {
    super(props);
    const { area } = props;
    this.now = area
      ? { title: area.title, all_agents: area.all_agents, agents: [...area.agents], chats: area.chats, folders: [...area.folders] }
      : { title: '', all_agents: false, agents: [], chats: 'nothing', folders: [] };
    this.isProject = true;
    this.before = JSON.stringify(this.now);
  }

  closed() {
    keepSafe(false);
  }

  set(changes) {
    Object.assign(this.now, changes);
    keepSafe(JSON.stringify(this.now) !== this.before);
    this.update();
  }

  view({ area, areas, agents }) {
    const { now } = this;
    return h(
      'form',
      {
        onsubmit: () => this.save(),
        ref: (node) => {
          this.node = node;
        },
      },
      h('h1', { tabindex: -1, focus: justArrived() }, area ? theirs(area.title) : t('areas.new.title')),
      h(Field, {
        label: t('areas.name'),
        value: now.title,
        wrong: this.wrong,
        maxlength: 80,
        autocomplete: 'off',
        dir: 'auto',
        oninput: (event) => this.set({ title: event.target.value }),
      }),
      !area &&
        h(Tick, {
          label: t('areas.project'),
          hint: t('areas.project.hint'),
          checked: this.isProject,
          onchange: (event) => {
            this.isProject = event.target.checked;
          },
        }),
      this.askWho(agents),
      this.askChats(),
      this.askFolders(),
      this.problem && trouble(this.problem),
      h('div', { class: 'step-foot' }, button(t('save'), null, { kind: 'main', type: 'submit' }), button(t('cancel'), () => this.leave())),
      area && !area.built_in && h(Fold, { label: t('areas.delete.open'), inside: () => [h('p', null, t('areas.delete.text')), button(t('areas.delete'), () => this.delete(area, areas), { kind: 'danger', sign: 'delete' })] }),
    );
  }

  askWho(agents) {
    const { now } = this;
    const connected = agents.filter((agent) => agent.connected || now.agents.includes(agent.id));
    const unknown = now.agents.filter((id) => !agents.some((agent) => agent.id === id)).map((id) => ({ id, name: id }));
    return h(
      'fieldset',
      { class: 'choices' },
      h('legend', null, t('areas.who')),
      h(Tick, { type: 'radio', name: this.who, label: t('areas.who.all'), hint: t('areas.who.all.hint'), checked: now.all_agents, onchange: () => this.set({ all_agents: true }) }),
      h(Tick, {
        type: 'radio',
        name: this.who,
        label: t('areas.who.some'),
        hint: t('areas.who.some.hint'),
        checked: !now.all_agents,
        onchange: () => this.set({ all_agents: false }),
        more:
          !now.all_agents &&
          h(
            'div',
            { class: 'choices', role: 'group', 'aria-label': t('areas.who.some') },
            connected.length + unknown.length === 0 && h('p', { class: 'quiet' }, t('areas.who.no_agents')),
            [...connected, ...unknown].map(({ id, name }) =>
              h(Tick, {
                key: id,
                label: theirs(name),
                checked: now.agents.includes(id),
                onchange: () => this.set({ agents: now.agents.includes(id) ? now.agents.filter((one) => one !== id) : [...now.agents, id] }),
              }),
            ),
          ),
      }),
    );
  }

  askChats() {
    return h(
      'fieldset',
      { class: 'choices' },
      h('legend', null, t('areas.chats')),
      CHATS.map(([name, label, hint]) =>
        h(Tick, { key: name, type: 'radio', name: this.chats, label: t(label), hint: t(hint), checked: this.now.chats === name, onchange: () => this.set({ chats: name }) }),
      ),
    );
  }

  askFolders() {
    const { folders } = this.now;
    return h(
      'fieldset',
      { class: 'choices' },
      h('legend', null, t('areas.folders')),
      h('p', { class: 'hint' }, t('areas.folders.hint')),
      folders.length > 0 &&
        h(
          'ul',
          { class: 'paths', role: 'list' },
          folders.map((path) =>
            h(
              'li',
              { key: path },
              icon('folder'),
              theirs(path, 'span', { class: 'path' }),
              button(t('areas.folders.remove'), () => this.set({ folders: folders.filter((one) => one !== path) }), { kind: 'quiet', 'aria-label': t('for_one', { action: t('areas.folders.remove'), title: path }) }),
            ),
          ),
        ),
      can.pickFolder
        ? button(t('areas.folders.add'), async () => this.addFolder(await pickFolder()), { sign: 'plus' })
        : h(Field, {
            label: t('areas.folders.path'),
            value: this.folder,
            autocomplete: 'off',
            spellcheck: 'false',
            dir: 'ltr',
            oninput: (event) => {
              this.folder = event.target.value;
            },
            onkeydown: (event) => {
              if (event.key !== 'Enter') return;
              event.preventDefault();
              this.addFolder(this.folder);
            },
            after: button(t('areas.folders.add'), () => this.addFolder(this.folder), { sign: 'plus' }),
          }),
    );
  }

  addFolder(path) {
    const folder = path?.trim();
    if (!folder) return;
    this.folder = '';
    this.set({ folders: [...new Set([...this.now.folders, folder])] });
  }

  async save() {
    const { area } = this.props;
    // A folder that was typed but not added yet is meant too.
    this.addFolder(this.folder);
    const { title, all_agents, agents, chats, folders } = this.now;
    this.wrong = title.trim() ? null : t('field.empty');
    this.problem = null;
    if (!this.wrong) {
      const which = area ? { id: area.id } : { project: this.isProject };
      try {
        await act('areas.save', { ...which, title: title.trim(), all_agents, agents, chats, folders });
        keepSafe(false);
        tell(say('saved', { title: title.trim() }));
        goInstead('areas');
        return;
      } catch (error) {
        if (error.code === 'exists') this.wrong = [withBoxes(error.message), ' ', error.hint && withBoxes(error.hint)];
        else this.problem = error;
      }
    }
    this.update();
    if (this.wrong) toFirstWrong(this.node);
  }

  async leave() {
    if (JSON.stringify(this.now) !== this.before && !(await askToLeave())) return;
    keepSafe(false);
    goInstead('areas');
  }

  async delete(area, areas) {
    const others = areas.filter((one) => one.id !== area.id);
    const count = Object.values(area.counts).reduce((sum, n) => sum + n, 0);
    const isDeleted = await openDialog({ title: t('areas.delete.title'), inside: ({ close }) => h(DeleteArea, { area, others, count, close }) });
    if (!isDeleted) return;
    keepSafe(false);
    tell(say('deleted', { title: area.title }));
    goInstead('areas');
  }
}

class DeleteArea extends Part {
  group = newId();
  moves = true;
  target = this.props.others[0].id;
  error = null;

  view({ area, others, count, close }) {
    return h(
      'form',
      { class: 'dialog-body', onsubmit: () => this.go(area, close) },
      h('p', null, say('areas.delete.what', { title: area.title, n: count })),
      count > 0 &&
        h(
          'fieldset',
          { class: 'choices' },
          h('legend', null, t('areas.delete.things')),
          h(Tick, {
            type: 'radio',
            name: this.group,
            label: t('areas.delete.move'),
            checked: this.moves,
            onchange: () => this.set(true),
            more:
              this.moves &&
              h(Field, {
                label: t('areas.delete.where'),
                tag: 'select',
                value: this.target,
                options: others.map((one) => ({ value: one.id, label: visible(one.title) })),
                onchange: (event) => {
                  this.target = event.target.value;
                },
              }),
          }),
          h(Tick, { type: 'radio', name: this.group, label: t('areas.delete.all'), hint: t('areas.delete.all.hint'), checked: !this.moves, onchange: () => this.set(false) }),
        ),
      this.error && trouble(this.error),
      h('div', { class: 'dialog-foot' }, button(t('areas.delete'), null, { kind: 'danger', type: 'submit' }), button(t('cancel'), () => close(null), { 'data-first': '' })),
    );
  }

  set(moves) {
    this.moves = moves;
    this.update();
  }

  async go({ id }, close) {
    try {
      await act('areas.delete', this.moves && this.props.count > 0 ? { id, move_to: this.target } : { id });
      close(true);
    } catch (error) {
      this.error = error;
      this.update();
    }
  }
}
