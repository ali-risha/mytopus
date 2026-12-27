// The words of the app for the things of the program: kinds, who did it, places.

import { h } from './dom.js';
import { t } from './text.js';
import { say, theirs } from './theirs.js';
import { icon } from './ui.js';

const KINDS = new Map([
  ['fact', 'kind.fact'],
  ['instruction', 'kind.instruction'],
  ['skill', 'kind.skill'],
  ['tool', 'kind.tool'],
  ['agent-file', 'kind.agent-file'],
  ['task', 'kind.task'],
  ['handoff', 'kind.handoff'],
  ['area', 'kind.area'],
]);
const COUNTS = new Map([
  ['fact', 'count.fact'],
  ['instruction', 'count.instruction'],
  ['skill', 'count.skill'],
  ['tool', 'count.tool'],
  ['agent-file', 'count.agent-file'],
  ['task', 'count.task'],
  ['handoff', 'count.handoff'],
]);

/** The settings of an area can wait for an OK like other things, but they are not part of the memory. */
export const isArea = (kind) => kind === 'area';
export const MEMORY_KINDS = [...KINDS.keys()].filter((kind) => !isArea(kind));
export const kindName = (kind) => (KINDS.has(kind) ? t(KINDS.get(kind)) : t('kind.other'));
const kindIcon = (kind) => icon(KINDS.has(kind) ? kind : 'fact');
/** "12 facts" */
export const kindCount = (kind, n) => (COUNTS.has(kind) ? t(COUNTS.get(kind), { n }) : t('count.other', { n }));
/** Whether a text of this kind is more like a program or a settings file than like prose. */
export const isCode = (kind) => kind === 'tool' || kind === 'agent-file';

export const kindTag = (kind) => h('span', { class: 'kind' }, kindIcon(kind), kindName(kind));

const agentOf = (by) => by.agent_name || by.agent || t('who.some_agent');

/** Who saved something, as children for h(): "Claude Code on Laptop". */
export function whoSaved(by) {
  if (by.who === 'person') return say('who.person', { computer: by.computer });
  if (by.who === 'folder') return say('who.folder', { computer: by.computer });
  if (by.who === 'import') return say('who.import', { agent: agentOf(by), computer: by.computer });
  return say('who.agent', { agent: agentOf(by), computer: by.computer });
}

const WHAT = new Map([
  ['created', 'what.created'],
  ['changed', 'what.changed'],
  ['deleted', 'what.deleted'],
]);
export const whatHappened = (what) => t(WHAT.get(what) ?? 'what.changed');

const areaTitle = (areas, id) => areas?.find((area) => area.id === id)?.title ?? id;

/** The name of an area, as an element. Before the areas are loaded, its id. */
export const areaName = (areas, id) => theirs(areaTitle(areas, id));

/** What was moved where, in one sentence. */
export const movedTo = (areas, id, title) => say('moved', { title, area: areaTitle(areas, id) });
export const movedManyTo = (areas, id, n) => say('moved.many', { n, area: areaTitle(areas, id) });

/** An agent's name from the list of agents, or its id. */
export const agentName = (agents, id) => agents?.find((agent) => agent.id === id)?.name ?? id;

// With the name of the plugin or the folder, and without it.
const SOURCES = new Map([
  ['account', ['from.account', 'from.account']],
  ['plugin', ['from.plugin', 'from.plugin.any']],
  ['command', ['from.command', 'from.command']],
  ['project', ['from.project', 'from.project.any']],
]);

/** Where an agent has something from, as children for h(). Null if it is just the person's or the agent's own. */
export function fromWhere(source) {
  if (!source || !SOURCES.has(source.kind)) return null;
  const [named, any] = SOURCES.get(source.kind);
  return source.name ? say(named, { name: source.name }) : t(any);
}

/** Where the copy is kept, in one line. */
export function placeText(place) {
  if (place.type === 'folder') return place.path;
  if (place.type === 'webdav') return place.url;
  if (place.type === 's3') return [place.endpoint, place.bucket, place.prefix].filter(Boolean).join(' / ');
  return `${place.user}@${place.host}:${place.path}`;
}
