// Finds characters that nobody can see or that turn the direction of a text around. They can be used to hide something
// from the person, so the screens show them as small boxes.
//
// The list is the same as in crates/core/src/names.rs, plus control characters. Left out are the places where such a
// character is normal: inside of emoji, and between letters of scripts that need it, such as Persian and Hindi.

const ONE =
  '[\\u0000-\\u0008\\u000b-\\u001f\\u007f-\\u009f\\u00ad\\u034f\\u061c\\u115f\\u1160\\u17b4\\u17b5\\u180b-\\u180f' +
  '\\u200b-\\u200f\\u2028-\\u202e\\u2060-\\u206f\\u2800\\u3164\\ufdd0-\\ufdef\\ufe00-\\ufe0f\\ufeff\\uffa0\\ufff0-\\ufffb' +
  '\\ufffe\\uffff\\u{1bca0}-\\u{1bca3}\\u{1d159}\\u{1d173}-\\u{1d17a}\\u{e0000}-\\u{e0fff}\\p{Cs}]';
// The flags of England, Scotland and Wales are a black flag with these hidden letters. After it, any others are a trick.
const HIDDEN_LETTERS = 0xe0000;
const BLACK_FLAG = '\u{1f3f4}';
const hide = (letters) => [...letters].map((letter) => String.fromCodePoint(HIDDEN_LETTERS + letter.codePointAt(0))).join('');
const FLAG = `${BLACK_FLAG}(?:${['gbeng', 'gbsct', 'gbwls'].map(hide).join('|')})\\u{e007f}`;
// More marks on one letter than any language has. They are drawn far outside of their line.
const MARKS_KEPT = 8;
const MARKS = `(?:(?!${ONE})\\p{M}){${MARKS_KEPT + 1},}`;
const ANY = new RegExp(`${ONE}|${MARKS}`, 'u');
const EVERY = new RegExp(`${FLAG}|${ONE}|${MARKS}`, 'gu');

const EMOJI = /[\p{Extended_Pictographic}\p{Emoji_Modifier}\ufe0f\u{e007f}]$/u;
const EMOJI_NEXT = /^\p{Extended_Pictographic}/u;
const EMOJI_BASE = /[\p{Emoji}\u20e3]$/u;
const HAN = /\p{Script=Han}$/u;
const MONGOLIAN = /\p{Script=Mongolian}$/u;
// Scripts in which the zero width joiner and non-joiner change how letters are written.
const JOINING = `[${'Arabic Syriac Mongolian Devanagari Bengali Gurmukhi Gujarati Oriya Tamil Telugu Kannada Malayalam Sinhala Khmer Myanmar'
  .split(' ')
  .map((script) => `\\p{Script=${script}}`)
  .join('')}]`;
const JOINING_BEFORE = new RegExp(`${JOINING}\\p{M}*$`, 'u');
const JOINING_AFTER = new RegExp(`^${JOINING}`, 'u');

/** After so many boxes in one text, the rest only gets a sign, or a hostile text could make the page slow. */
const MOST_BOXES = 300;
const SIGN = '\u25af';

export const hasHidden = (text) => ANY.test(text);

function isNormal(text, at, end, code) {
  const before = text.slice(Math.max(0, at - 12), at);
  const after = text.slice(end, end + 4);
  if (code === 0x0d) return after === '' || after.startsWith('\n');
  if (code === 0xfe0f || code === 0xfe0e) return EMOJI_BASE.test(before);
  if ((code >= 0xfe00 && code <= 0xfe02) || (code >= 0xe0100 && code <= 0xe01ef)) return HAN.test(before);
  if (code >= 0x180b && code <= 0x180f) return MONGOLIAN.test(before);
  if (code === 0x200d && EMOJI.test(before) && EMOJI_NEXT.test(after)) return true;
  if (code === 0x200c || code === 0x200d) return JOINING_BEFORE.test(before) && JOINING_AFTER.test(after);
  return false;
}

/** Everything hidden in a text, in runs that touch each other: { from, to, codes, count, letters, marks }. */
function runs(text) {
  const out = [];
  for (const found of text.matchAll(EVERY)) {
    if (found[0].startsWith(BLACK_FLAG)) continue;
    let at = found.index;
    const end = at + found[0].length;
    const code = found[0].codePointAt(0);
    const isMarks = [...found[0]].length > 1;
    if (isMarks) {
      at += [...found[0]].slice(0, MARKS_KEPT).join('').length;
    } else if (isNormal(text, at, end, code)) {
      continue;
    }
    let run = out.at(-1);
    if (!run || run.to !== at) {
      run = { from: at, to: at, codes: new Set(), count: 0, letters: '', marks: 0 };
      out.push(run);
    }
    run.to = end;
    if (isMarks) {
      run.marks += [...found[0]].length - MARKS_KEPT;
    } else {
      run.codes.add(code);
      run.count += 1;
      const letter = code - HIDDEN_LETTERS;
      if (letter >= 0x20 && letter < 0x7f) run.letters += String.fromCharCode(letter);
    }
  }
  return out;
}

/**
 * Cut a text into parts: { text } is what can be seen. The others stand for hidden characters: `codes` are the
 * different ones, `count` is how many, `letters` is what they spell if they are hidden letters, `marks` is the number of
 * marks that were too many on one letter.
 */
export function takeApart(text) {
  if (!hasHidden(text)) return [{ text }];
  const parts = [];
  const all = runs(text);
  let from = 0;
  for (const run of all.slice(0, MOST_BOXES)) {
    if (run.from > from) parts.push({ text: text.slice(from, run.from) });
    parts.push({ codes: [...run.codes], count: run.count, letters: run.letters, marks: run.marks });
    from = run.to;
  }
  let rest = '';
  for (const run of all.slice(MOST_BOXES)) {
    rest += text.slice(from, run.from) + SIGN;
    from = run.to;
  }
  rest += text.slice(from);
  if (rest || parts.length === 0) parts.push({ text: rest });
  return parts;
}

/** How many hidden characters there are. */
export function countHidden(text) {
  return hasHidden(text) ? runs(text).reduce((sum, run) => sum + run.count + run.marks, 0) : 0;
}

/** The text without them. */
export function withoutHidden(text) {
  if (!hasHidden(text)) return text;
  let out = '';
  let from = 0;
  for (const run of runs(text)) {
    out += text.slice(from, run.from);
    from = run.to;
  }
  return out + text.slice(from);
}
