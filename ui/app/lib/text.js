// Texts of the app, numbers and dates in the language of the person.
//
// A text is a plain sentence with places for values: 'Hello {name}'. A text that depends on a number has one form for
// each plural category of the language: { one: '{n} thing', other: '{n} things' }, chosen by the value n.

import { hasHidden, takeApart } from './hidden.js';
import { LANGUAGES } from '../strings/languages.js';

const PLACE = /\{(\w+)\}/;
const MOST_TIME = 8.64e15;
const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;

let texts = {};
let language = 'en';
let region = 'en';
let plurals = new Intl.PluralRules('en');
let formats = {};

/** Load a language. An unknown one becomes English. */
export async function useLanguage(wanted) {
  language = Object.hasOwn(LANGUAGES, wanted) ? wanted : 'en';
  const { dir, load } = LANGUAGES[language];
  texts = { ...(await LANGUAGES.en.load()).default, ...(await load()).default };
  // Dates and times also depend on where the person lives: 12/24 at 2 PM, or 24/12 at 14:00.
  region = navigator.languages.find((code) => code.split('-')[0] === language) ?? language;
  plurals = new Intl.PluralRules(region);
  formats = {};
  document.documentElement.lang = language;
  document.documentElement.dir = dir;
}

export const languageNow = () => language;

function find(key, values) {
  const text = Object.hasOwn(texts, key) ? texts[key] : undefined;
  if (text === undefined) {
    console.error(`There is no text for ${key}.`);
    return key;
  }
  return typeof text === 'string' ? text : (text[plurals.select(values.n)] ?? text.other);
}

/** The parts of a text: strings, and { value } where a value goes. A value is never searched for places again. */
export function textParts(key, values = {}) {
  return find(key, values)
    .split(PLACE)
    .map((part, index) => (index % 2 === 0 ? part : { value: Object.hasOwn(values, part) ? values[part] : `{${part}}` }));
}

/** A text as a plain string, for labels and for texts without anything from outside in them. */
export function t(key, values) {
  return textParts(key, values)
    .map((part) => (typeof part === 'string' ? part : typeof part.value === 'number' ? number(part.value) : visible(part.value)))
    .join('');
}

/** A foreign text for a place that can only hold a plain string: hidden characters are written as their code. */
export function visible(text) {
  const string = String(text);
  if (!hasHidden(string)) return string;
  return takeApart(string)
    .map((part) => part.text ?? (part.codes.length === 1 ? `[${codeName(part.codes[0])}]` : `[${part.count + part.marks}]`))
    .join('');
}

export const codeName = (code) => `U+${code.toString(16).toUpperCase().padStart(4, '0')}`;

/** The start of a long text, without cutting a character in two. */
export const startOf = (text, length) => text.slice(0, text.codePointAt(length - 1) > 0xffff ? length - 1 : length);

function format(name, make) {
  formats[name] ??= make();
  return formats[name];
}

export const number = (value) => format('number', () => new Intl.NumberFormat(region)).format(value);

const isTime = (time) => Number.isFinite(time) && Math.abs(time) <= MOST_TIME;

function dated(name, options, time) {
  return isTime(time) ? format(name, () => new Intl.DateTimeFormat(region, options)).format(time) : '';
}

/** 24 December 2026 at 14:05, in the way of the language. */
export const fullTime = (time) => dated('full', { dateStyle: 'long', timeStyle: 'short' }, time);
export const clock = (time) => dated('clock', { timeStyle: 'short' }, time);
export const date = (time) => dated('date', { dateStyle: 'medium' }, time);

const startOfDay = (time) => new Date(time).setHours(0, 0, 0, 0);

/** "today", "yesterday", or the date. */
export function day(time) {
  if (!isTime(time)) return '';
  const days = Math.round((startOfDay(time) - startOfDay(Date.now())) / DAY);
  if (days > 0 || days < -1) return date(time);
  return format('days', () => new Intl.RelativeTimeFormat(region, { numeric: 'auto' })).format(days, 'day');
}

/** "3 minutes ago", for longer ago the date. */
export function ago(time) {
  if (!isTime(time)) return '';
  const span = Date.now() - time;
  const relative = format('ago', () => new Intl.RelativeTimeFormat(region, { numeric: 'always' }));
  if (Math.abs(span) < MINUTE) return t('time.now');
  if (Math.abs(span) < HOUR) return relative.format(-Math.trunc(span / MINUTE), 'minute');
  if (Math.abs(span) < DAY) return relative.format(-Math.trunc(span / HOUR), 'hour');
  if (Math.abs(span) < 30 * DAY) return relative.format(-Math.trunc(span / DAY), 'day');
  return date(time);
}

/** "today, 14:02 to 14:20" */
export function span(from, to) {
  if (!isTime(from) || !isTime(to)) return '';
  if (startOfDay(from) !== startOfDay(to)) return t('time.days', { from: day(from), to: day(to) });
  if (clock(from) === clock(to)) return t('time.day', { day: day(from), time: clock(from) });
  return t('time.span', { day: day(from), from: clock(from), to: clock(to) });
}

export function fileSize(bytes) {
  const [unit, divide] = bytes < 1000 ? ['byte', 1] : bytes < 1_000_000 ? ['kilobyte', 1000] : ['megabyte', 1_000_000];
  return format(`size-${unit}`, () => new Intl.NumberFormat(region, { style: 'unit', unit, unitDisplay: 'short', maximumFractionDigits: 1 })).format(bytes / divide);
}
