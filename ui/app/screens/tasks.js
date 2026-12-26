// Tasks that the person and the agents share: open, in progress, done.

import { call } from '../bridge.js';
import { openDialog } from '../lib/dialog.js';
import { h, Part } from '../lib/dom.js';
import { Lines } from '../lib/lines.js';
import { act } from '../lib/live.js';
import { tell } from '../lib/news.js';
import { head, Screen } from '../lib/screen.js';
import { clock, startOf, t, visible } from '../lib/text.js';
import { askToLeave, TextBox } from '../lib/textbox.js';
import { say, theirs, withBoxes } from '../lib/theirs.js';
import { button, Field, Fold, icon, iconButton, note, nothing, since, toFirstWrong, trouble } from '../lib/ui.js';
import { areaName } from '../lib/words.js';

const FIRST = 20;
const SHORT_TEXT = 240;
const SHORT_LINES = 4;

const LANES = [
  { name: 'open', title: 'tasks.open', none: 'tasks.open.none', states: ['open'] },
  { name: 'claimed', title: 'tasks.claimed', none: 'tasks.claimed.none', states: ['claimed'] },
  { name: 'done', title: 'tasks.done', none: 'tasks.done.none', states: ['done', 'cancelled'] },
];

export class Tasks extends Screen {
  area = '';
  tasks = this.ask(() => call('tasks.list', this.area ? { area: this.area } : {}));
  areas = this.ask(() => call('areas.list'));

  view() {
    const areas = this.areas.data?.areas ?? [];
    return h(
      'div',
      { class: 'screen' },
      head(t('tasks.title'), { intro: t('tasks.intro'), action: button(t('tasks.new'), () => this.write(areas), { kind: 'main', sign: 'plus' }) }),
      areas.length > 1 &&
        h(Field, {
          label: t('memory.area'),
          className: 'inline',
          tag: 'select',
          value: this.area,
          options: [{ value: '', label: t('memory.area.all') }, ...areas.map((area) => ({ value: area.id, label: visible(area.title) }))],
          onchange: (event) => {
            this.area = event.target.value;
            this.tasks.load();
          },
        }),
      this.tasks.show((data) => this.board(data, areas)),
    );
  }

  board({ tasks, warnings }, areas) {
    if (tasks.length === 0) return nothing(t('tasks.none'), t('tasks.none.text'));
    return [
      warnings.map((text, index) => h('div', { key: index }, note('warn', withBoxes(text)))),
      h(
        'div',
        { class: 'board' },
        LANES.map((lane) =>
          h(Lane, {
            key: lane.name,
            lane,
            tasks: tasks.filter((task) => lane.states.includes(task.state)),
            areas,
            edit: (task) => this.write(areas, task),
          }),
        ),
      ),
    ];
  }

  async write(areas, task) {
    const title = await openDialog({
      title: t(task ? 'tasks.edit' : 'tasks.new'),
      inside: ({ close, guard }) => h(TaskForm, { areas, task, area: this.area, close, guard }),
    });
    if (title === null) return;
    tell(say('saved', { title }));
    await this.tasks.load();
  }
}

class Lane extends Part {
  shown = FIRST;

  view({ lane, tasks, areas, edit }) {
    const rest = tasks.length - this.shown;
    return h(
      'section',
      { class: `lane ${lane.name}` },
      h('h2', null, t(lane.title), ' ', h('span', { class: 'count' }, tasks.length)),
      tasks.length === 0
        ? h('p', { class: 'quiet' }, t(lane.none))
        : h('ul', { role: 'list' }, tasks.slice(0, this.shown).map((task) => this.card(task, areas, edit))),
      rest > 0 &&
        button(t('list.more', { n: rest }), () => {
          this.shown += 100;
          this.update();
        }),
    );
  }

  card(task, areas, edit) {
    const { title, text, state, agent_name: agent, until, branch, files, at } = task;
    const isLong = text.length > SHORT_TEXT || text.split('\n').length > SHORT_LINES;
    const isOver = state === 'done' || state === 'cancelled';
    return h(
      'li',
      { key: task.id, class: 'card task' },
      h(
        'div',
        { class: 'task-head' },
        h('h3', null, theirs(title || t('no_title'), 'span')),
        !isOver && iconButton('edit', t('for_one', { action: t('edit'), title }), () => edit(task)),
      ),
      text && !isLong && theirs(text, 'p', { class: 'task-text' }),
      isLong && theirs(startOf(text, 2 * SHORT_TEXT), 'p', { class: 'task-text is-cut' }),
      isLong && h(Fold, { label: t('tasks.all_text'), inside: () => h(Lines, { text, className: 'page' }) }),
      state === 'claimed' && h('p', { class: 'task-agent' }, icon('agents'), h('span', null, this.who(agent, until))),
      h('p', { class: 'meta' }, areaName(areas, task.area), since(at), state === 'cancelled' && h('span', { class: 'flag calm' }, t('tasks.cancelled'))),
      (branch || files.length > 0) &&
        h(Fold, {
          label: t('tasks.details'),
          inside: () => [
            branch && h('p', null, t('tasks.branch'), ' ', theirs(branch, 'code')),
            files.length > 0 && h('ul', { class: 'paths' }, files.map((path, index) => h('li', { key: index }, theirs(path, 'span', { class: 'path' })))),
          ],
        }),
      h('div', { class: 'actions' }, isOver ? this.set(task, 'tasks.reopen', 'open', 'tasks.reopened') : this.actions(task)),
    );
  }

  who(agent, until) {
    const name = agent ?? t('who.some_agent');
    return until ? say('task.working_until', { agent: name, time: clock(until) }) : say('task.working', { agent: name });
  }

  actions(task) {
    return [
      this.set(task, 'tasks.set_done', 'done', 'tasks.is_done'),
      task.state === 'claimed' ? this.set(task, 'tasks.release', 'open', 'tasks.released') : this.set(task, 'tasks.cancel', 'cancelled', 'tasks.is_cancelled'),
    ];
  }

  /** A button that changes the state of a task. An agent can't get its task back by undoing, so then there is no undo. */
  set({ id, title, state }, label, wanted, said) {
    const before = state === 'claimed' ? 'open' : state;
    const undo = before === wanted ? undefined : () => act('tasks.set', { id, state: before });
    return button(
      t(label),
      async () => {
        await act('tasks.set', { id, state: wanted });
        tell(say(said, { title }), { undo });
      },
      { kind: 'quiet', 'aria-label': t('for_one', { action: t(label), title }) },
    );
  }
}

class TaskForm extends Part {
  title = this.props.task?.title ?? '';
  text = this.props.task?.text ?? '';
  area = this.props.task?.area ?? (this.props.area || 'personal');
  wrong = null;
  problem = null;

  opened() {
    const { task, close, guard } = this.props;
    guard(async () => {
      const isTouched = this.title !== (task?.title ?? '') || this.text !== (task?.text ?? '');
      if (!isTouched || (await askToLeave())) close(null);
    });
  }

  view({ areas, close }) {
    return h(
      'form',
      {
        class: 'dialog-body',
        onsubmit: () => this.save(),
        ref: (node) => {
          this.node = node;
        },
      },
      h(Field, {
        label: t('tasks.what'),
        value: this.title,
        wrong: this.wrong,
        dir: 'auto',
        maxlength: 300,
        autocomplete: 'off',
        'data-first': '',
        oninput: (event) => {
          this.title = event.target.value;
        },
      }),
      h(TextBox, {
        label: t('tasks.text'),
        initial: this.text,
        rows: 5,
        changed: (text) => {
          this.text = text;
        },
      }),
      areas.length > 1 &&
        h(Field, {
          label: t('memory.area'),
          tag: 'select',
          value: this.area,
          options: areas.map((area) => ({ value: area.id, label: visible(area.title) })),
          onchange: (event) => {
            this.area = event.target.value;
          },
        }),
      this.problem && trouble(this.problem),
      h('div', { class: 'dialog-foot' }, button(t('save'), null, { kind: 'main', type: 'submit' }), button(t('cancel'), () => close(null))),
    );
  }

  async save() {
    const { task, close } = this.props;
    const title = this.title.trim();
    this.wrong = title ? null : t('editor.title.missing');
    this.problem = null;
    if (title) {
      try {
        await act('tasks.save', { ...(task && { id: task.id }), area: this.area, title, text: this.text });
        close(title);
        return;
      } catch (error) {
        this.problem = error;
      }
    }
    this.update();
    if (this.wrong) toFirstWrong(this.node);
  }
}
