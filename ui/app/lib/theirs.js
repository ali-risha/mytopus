// Shows texts that are not from the app itself: from agents, files, other computers, and from the person.
//
// Each one gets an element of its own with dir="auto". So Arabic runs from right to left, and nothing in the text can
// turn the words around it. Characters that nobody can see are shown as small boxes with their name.

import { h, isPiece } from './dom.js';
import { takeApart } from './hidden.js';
import { codeName, number, t, textParts } from './text.js';

const NAMES = new Map([
  [0x0000, 'hidden.0000'],
  [0x000d, 'hidden.000d'],
  [0x001b, 'hidden.001b'],
  [0x00ad, 'hidden.00ad'],
  [0x061c, 'hidden.061c'],
  [0x200b, 'hidden.200b'],
  [0x200c, 'hidden.200c'],
  [0x200d, 'hidden.200d'],
  [0x200e, 'hidden.200e'],
  [0x200f, 'hidden.200f'],
  [0x2028, 'hidden.2028'],
  [0x2029, 'hidden.2029'],
  [0x202a, 'hidden.202a'],
  [0x202b, 'hidden.202b'],
  [0x202c, 'hidden.202c'],
  [0x202d, 'hidden.202d'],
  [0x202e, 'hidden.202e'],
  [0x2060, 'hidden.2060'],
  [0x2066, 'hidden.2066'],
  [0x2067, 'hidden.2067'],
  [0x2068, 'hidden.2068'],
  [0x2069, 'hidden.2069'],
  [0xfeff, 'hidden.feff'],
]);

const nameOf = (code) => (NAMES.has(code) ? t(NAMES.get(code)) : t('hidden.other', { code: codeName(code) }));

function box({ codes, count, letters, marks }) {
  let label;
  if (marks) label = t('hidden.marks', { n: marks });
  else if (letters) label = t('hidden.letters', { letters });
  else if (codes.length > 2) label = t('hidden.several', { n: count });
  else if (count > codes.length) label = t('hidden.times', { name: codes.map(nameOf).join(', '), n: count });
  else label = codes.map(nameOf).join(', ');
  return h('span', { class: 'unseen', title: codes.slice(0, 5).map(codeName).join(' ') }, label);
}

/** The parts of a foreign text as children for h(). */
export function withBoxes(text) {
  return takeApart(String(text)).map((part) => part.text ?? box(part));
}

/** A foreign text in an element of its own. */
export function theirs(text, tag = 'bdi', props = null) {
  return h(tag, { ...props, dir: 'auto' }, withBoxes(text));
}

/** A text of the app with values in it, as children for h(). Values that are strings are foreign texts. */
export function say(key, values) {
  return textParts(key, values).map((part) => {
    if (typeof part === 'string') return part;
    if (isPiece(part.value)) return part.value;
    return typeof part.value === 'number' ? number(part.value) : theirs(part.value);
  });
}
