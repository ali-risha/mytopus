// Settings: where the copy is kept, what comes in from the agents, the look, the language, folders, saving everything as files, and about the app.

import { call, can, pickFolder, startWithComputer } from '../bridge.js';
import { askFirst } from '../lib/dialog.js';
import { h, Part } from '../lib/dom.js';
import { act, live } from '../lib/live.js';
import { useSettings } from '../lib/look.js';
import { tell } from '../lib/news.js';
import { head, Screen } from '../lib/screen.js';
import { t } from '../lib/text.js';
import { say, theirs } from '../lib/theirs.js';
import { button, Field, Fold, newId, note, programNote, since, Tick, toFirstWrong, trouble } from '../lib/ui.js';
import { placeText } from '../lib/words.js';
import { LANGUAGES } from '../strings/languages.js';
import { Incoming } from './incoming.js';
import { asRequest, lookAt, otherBrain, PlacePicker } from './place.js';

const LOOKS = [
  ['system', 'settings.look.system'],
  ['light', 'settings.look.light'],
  ['dark', 'settings.look.dark'],
];

/** Settings with some changes. What comes in from the agents has a choice for each kind, and only the named ones change. */
const withChanges = (settings, { sync, ...others }) => ({ ...settings, ...others, ...(sync && { sync: { ...settings.sync, ...sync } }) });

export class Settings extends Screen {
  look = newId();
  /** What the person has just chosen, as long as the program does not know it. An older answer must not hide it. */
  unsaved = {};
  settings = this.ask(async () => withChanges(await call('settings.get'), this.unsaved));
  copy = this.ask(() => call('copy.get'));
  starts = null;
  saved = Promise.resolve();

  async opened() {
    super.opened();
    if (!can.startWithComputer) return;
    try {
      this.starts = await startWithComputer();
      this.update();
    } catch {
      // Then this setting is not shown.
    }
  }

  view() {
    return h(
      'div',
      { class: 'screen narrow settings' },
      head(t('settings.title')),
      this.copy.show((data) => h(Copy, { ...data, changed: () => this.copy.load() })),
      this.settings.show((settings) => [
        h(Incoming, { choices: settings.sync, choose: (sync) => this.set({ sync }) }),
        h(
          'section',
          null,
          h(
            'fieldset',
            { class: 'choices in-row' },
            h('legend', null, t('settings.look')),
            LOOKS.map(([theme, label]) => h(Tick, { key: theme, type: 'radio', name: this.look, label: t(label), checked: settings.theme === theme, onchange: () => this.set({ theme }) })),
          ),
          h(Field, {
            label: t('settings.language'),
            hint: Object.keys(LANGUAGES).length === 1 ? t('settings.language.hint') : null,
            tag: 'select',
            value: settings.language,
            options: Object.entries(LANGUAGES).map(([value, { name }]) => ({ value, label: name })),
            onchange: (event) => this.set({ language: event.target.value }),
          }),
        ),
        h(
          'section',
          null,
          h('h2', null, t('settings.safety')),
          h(Tick, {
            label: t('settings.approve'),
            hint: t('settings.approve.hint'),
            checked: settings.approve_on_each_computer,
            onchange: (event) => this.set({ approve_on_each_computer: event.target.checked }),
          }),
        ),
        this.starts !== null &&
          h(
            'section',
            null,
            h('h2', null, t('settings.start')),
            h(Tick, {
              label: t('start_with_computer'),
              hint: t('start_with_computer.hint'),
              checked: this.starts,
              onchange: async (event) => {
                this.starts = await startWithComputer(event.target.checked);
                this.update();
              },
            }),
          ),
        h(
          'section',
          null,
          h('h2', null, t('settings.folders')),
          this.folder('settings.brain_folder', 'settings.brain_folder.hint', settings.brain_folder, 'brain_folder'),
          h(Fold, { label: t('settings.data_folder.open'), inside: () => this.folder('settings.data_folder', 'settings.data_folder.hint', settings.data_folder, 'data_folder') }),
        ),
        h(Export),
      ]),
      h(
        'section',
        null,
        h('h2', null, t('settings.about')),
        h('p', null, t('settings.about.version', { version: live.state.version })),
        h('p', null, t('settings.about.text')),
      ),
    );
  }

  folder(label, hint, path, what) {
    return h(
      'div',
      { class: 'folder' },
      h('div', null, h('h3', null, t(label)), theirs(path, 'p', { class: 'path' }), h('p', { class: 'hint' }, t(hint))),
      button(t('settings.open_folder'), () => call('open', { what }), { sign: 'folder', 'aria-label': t('for_one', { action: t('settings.open_folder'), title: t(label) }) }),
    );
  }

  async set(changes) {
    // At once, so that the page does not wait for the program.
    this.settings.data = withChanges(this.settings.data, changes);
    this.unsaved = withChanges(this.unsaved, changes);
    // But the program gets one change after the other, so that the last choice is the one that stays.
    const saving = this.saved.then(() => call('settings.set', changes));
    const saved = saving.catch(() => {});
    this.saved = saved;
    await useSettings(this.settings.data);
    this.update();
    try {
      await saving;
    } finally {
      // While another change is on its way, the program still has the choice before it.
      if (this.saved === saved) {
        this.unsaved = {};
        await this.settings.load();
      }
    }
  }
}

/** Where the copy is kept, and how to change that. */
class Copy extends Part {
  isChoosing = false;
  isOther = false;
  problem = null;

  view({ place, suggestions }) {
    return h('section', null, h('h2', null, t('settings.copy')), this.isChoosing ? this.choose(place, suggestions) : this.now(place));
  }

  now(place) {
    const { copy } = live.state;
    if (place === null) {
      return [
        note('warn', t('settings.copy.none'), t('settings.copy.none.hint')),
        h('div', { class: 'actions' }, button(t('settings.copy.choose'), () => this.turn(true), { kind: 'main' })),
      ];
    }
    return [
      h('p', { class: 'where' }, h('strong', null, theirs(copy.label ?? t('copy.place'))), h('br'), theirs(placeText(place), 'span', { class: 'path' })),
      copy.problem
        ? programNote('problem', copy.problem)
        : h('p', { class: 'meta' }, copy.busy ? t('water.busy') : copy.last === null ? t('settings.copy.never') : [t('settings.copy.last'), ' ', since(copy.last)]),
      h('div', { class: 'actions' }, button(t('settings.copy.now'), () => act('copy.now', {}), { sign: 'refresh', disabled: copy.busy }), button(t('settings.copy.change'), () => this.turn(true))),
      h(Fold, { label: t('settings.copy.off'), inside: () => [h('p', null, t('settings.copy.off.text')), button(t('settings.copy.off.yes'), () => this.stop(), { kind: 'danger' })] }),
    ];
  }

  choose(place, suggestions) {
    return h(
      'form',
      {
        onsubmit: () => this.save(),
        ref: (node) => {
          this.node = node;
        },
      },
      place !== null && h('p', null, t('settings.copy.change.text')),
      h(PlacePicker, {
        ref: (picker) => {
          this.picker = picker;
        },
        places: suggestions,
        start: place ?? undefined,
        wants: 'any',
        legend: t('place'),
        changed: () => this.clear(),
      }),
      this.isOther && otherBrain(),
      this.problem && trouble(this.problem),
      h('div', { class: 'step-foot' }, button(t('settings.copy.use'), null, { kind: 'main', type: 'submit' }), button(t('cancel'), () => this.turn(false))),
    );
  }

  turn(isChoosing) {
    this.isChoosing = isChoosing;
    this.clear();
  }

  clear() {
    this.problem = null;
    this.isOther = false;
    this.update();
  }

  async save() {
    this.clear();
    const choice = this.picker.take();
    if (!choice) return;
    if (choice.place === null) {
      if (this.props.place === null) this.turn(false);
      else await this.stop();
      return;
    }
    try {
      const found = await lookAt(choice);
      this.isOther = found === 'other';
      if (found === 'empty' || found === 'mine') {
        await act('copy.set', asRequest(choice));
        tell(t('settings.copy.done'));
        await this.props.changed();
        this.turn(false);
      }
    } catch (error) {
      this.problem = error;
    }
    this.update();
  }

  async stop() {
    const isOff = await askFirst({
      title: t('settings.copy.off'),
      text: [t('settings.copy.off.text'), t('settings.copy.off.more')],
      yes: t('settings.copy.off.yes'),
      danger: true,
      act: () => act('copy.set', { place: null }),
    });
    if (!isOff) return;
    tell(t('settings.copy.off.done'));
    await this.props.changed();
    this.turn(false);
  }
}

/** Everything as readable files. */
class Export extends Part {
  path = '';
  wrong = null;
  problem = null;

  view() {
    return h(
      'section',
      null,
      h('h2', null, t('export.title')),
      h('p', null, t('export.text')),
      h(
        'form',
        {
          onsubmit: () => this.go(),
          ref: (node) => {
            this.node = node;
          },
        },
        h(Field, {
          label: t('export.path'),
          hint: t('export.path.hint'),
          value: this.path,
          wrong: this.wrong,
          autocomplete: 'off',
          spellcheck: 'false',
          dir: 'ltr',
          oninput: (event) => {
            this.path = event.target.value;
          },
          after:
            can.pickFolder &&
            button(
              t('pick_folder'),
              async () => {
                this.path = (await pickFolder()) ?? this.path;
                this.update();
              },
              { sign: 'folder' },
            ),
        }),
        this.problem && trouble(this.problem),
        button(t('export.go'), null, { type: 'submit', sign: 'export' }),
      ),
    );
  }

  async go() {
    const path = this.path.trim();
    this.wrong = path ? null : t('field.empty');
    this.problem = null;
    if (path) {
      try {
        const { files } = await call('export', { path });
        this.path = '';
        tell(say('export.done', { n: files, path }));
      } catch (error) {
        this.problem = error;
      }
    }
    this.update();
    if (this.wrong) toFirstWrong(this.node);
  }
}
