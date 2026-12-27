// Builds the page and keeps it up to date.
//
// Everything on the screens is made here and nowhere else, so this file is what keeps hostile text harmless:
// a text can only ever become a text node, tags and attributes come from the fixed lists below, and addresses are
// checked. There is no way from here to HTML as a string.
//
// h() describes what should be there, draw() changes the page so that it looks like that. What is already right stays
// untouched, so the focus, the caret and the scroll position survive when new data arrives.

const TAGS = new Set(
  `a article aside bdi br button code dd details dialog div dl dt em fieldset footer form h1 h2 h3 h4 header hr img
   input label legend li main mark nav ol optgroup option p pre section select small span strong summary textarea time
   ul`.split(/\s+/),
);

// Set as they are. aria-... and data-... are allowed too.
const PLAIN = new Set(
  `accept alt autocapitalize autocomplete class datetime dir enterkeyhint for id inputmode lang max maxlength min name
   placeholder role rows spellcheck step tabindex title type`.split(/\s+/),
);

// Either there or not.
const FLAGS = new Set(['checked', 'disabled', 'hidden', 'inert', 'multiple', 'novalidate', 'open', 'readonly', 'required']);

const EVENTS = new Set(
  `onblur oncancel onchange onclick onclose onfocus oninput onkeydown onpaste onsubmit ontoggle`.split(/\s+/),
);

const OWN_LINK = /^#\/[\w%.~!*'()/-]*$/;
const OWN_PICTURE = /^(?:art\/)?[a-z-]+\.svg$/;
const DATA_PICTURE = /^data:image\/svg\+xml;base64,[A-Za-z0-9+/]+=*$/;

const TEXT = Symbol('text');
const HOME = Symbol('home');
const NONE = Object.freeze({});

// Only pieces made by h() count as elements. An object that comes from an answer is never one, whatever it looks like.
class Piece {
  constructor(type, props, kids) {
    this.type = type;
    this.props = props;
    this.kids = kids;
  }
}

/**
 * Describe an element or a Part. Children can be texts, numbers, pieces and lists of them. null and false are nothing.
 * Special properties: `key` (which one it is; for another key everything is made anew), `ref` (called with the element or
 * Part once it is on the page), `focus` (move the focus here once), `initial` (first value of a field; `value` instead
 * always holds the field to it).
 */
export function h(type, props, ...kids) {
  return new Piece(type, props ?? NONE, places(kids, '', []));
}

export const isPiece = (value) => value instanceof Piece;

/** Every child gets a place, so that it is found again even if the ones before it come and go. */
function places(kids, prefix, out) {
  kids.forEach((kid, index) => {
    if (Array.isArray(kid)) {
      places(kid, `${prefix}${index}.`, out);
    } else if (kid !== null && kid !== undefined && typeof kid !== 'boolean') {
      const piece = isPiece(kid) ? kid : new Piece(TEXT, String(kid), null);
      const key = isPiece(kid) ? kid.props.key : undefined;
      out.push({ place: key === undefined ? prefix + index : `${prefix}#${key}`, piece });
    }
  });
  return out;
}

/** A piece of the page with its own memory. view() says what it looks like, update() draws it again. */
export class Part {
  constructor(props) {
    this.props = props;
  }

  /** Called once when it is on the page. */
  opened() {}

  /** Called once when it is taken away. */
  closed() {}

  get isOpen() {
    return Boolean(this[HOME]);
  }

  update() {
    if (this[HOME]) work(() => redraw(this[HOME]));
  }
}

// ---- drawing ----

let onBroken = (error) => {
  throw error;
};
let onProblem = (error) => {
  throw error;
};

/** What to do when drawing fails, and when an action of the person fails. */
export function whenThingsFail(broken, problem) {
  onBroken = broken;
  onProblem = problem;
}

let later = [];
let working = false;

/** Change the page, then do what had to wait for it, and look after the focus. */
function work(change) {
  if (working) {
    later.push(() => work(change));
    return;
  }
  working = true;
  const stops = focusStops();
  try {
    change();
  } catch (error) {
    later = [];
    working = false;
    onBroken(error);
    return;
  }
  working = false;
  keepFocus(stops);
  const waiting = later;
  later = [];
  for (const next of waiting) next();
}

/** Fill an empty element of the page. Returns a function that takes everything away again. */
export function mount(root, piece) {
  let made;
  work(() => {
    made = build(piece);
    root.append(nodeOf(made));
  });
  return () => {
    if (!made) return;
    nodeOf(made).remove();
    drop(made);
    made = null;
  };
}

const nodeOf = (made) => (made.part ? nodeOf(made.inner) : made.node);

function build(piece) {
  if (piece.type === TEXT) return { piece, node: document.createTextNode(piece.props) };
  if (typeof piece.type === 'function') {
    const part = new piece.type(piece.props);
    const made = { piece, part };
    made.inner = build(part.view(piece.props));
    part[HOME] = made;
    later.push(() => {
      if (!part.isOpen) return;
      part.opened();
      piece.props.ref?.(part);
    });
    return made;
  }
  if (!TAGS.has(piece.type)) throw new Error(`The element ${String(piece.type)} is not allowed.`);
  const node = document.createElement(piece.type);
  const kids = piece.kids.map(({ place, piece: kid }) => ({ place, made: build(kid) }));
  for (const { made } of kids) node.append(nodeOf(made));
  // After the children, because a <select> only takes a value that is in its list.
  setAll(node, NONE, piece.props);
  return { piece, node, kids };
}

function change(made, piece) {
  const before = made.piece;
  if (before === piece) return;
  made.piece = piece;
  if (piece.type === TEXT) {
    if (before.props !== piece.props) made.node.data = piece.props;
  } else if (made.part) {
    redraw(made);
  } else {
    changeKids(made, piece.kids);
    setAll(made.node, before.props, piece.props);
  }
}

function redraw(made) {
  made.part.props = made.piece.props;
  const next = made.part.view(made.part.props);
  const { type, props } = made.inner.piece;
  if (type === next.type && props.key === next.props.key) {
    change(made.inner, next);
    return;
  }
  const old = made.inner;
  made.inner = build(next);
  nodeOf(old).replaceWith(nodeOf(made.inner));
  drop(old);
}

function changeKids(made, pieces) {
  const old = new Map();
  const gone = [];
  for (const kid of made.kids) {
    if (old.has(kid.place)) gone.push(kid.made);
    else old.set(kid.place, kid.made);
  }
  const kids = pieces.map(({ place, piece }) => {
    const same = old.get(place);
    if (same && same.piece.type === piece.type) {
      old.delete(place);
      change(same, piece);
      return { place, made: same };
    }
    return { place, made: build(piece) };
  });
  // First take away what is gone. Then nothing that stays has to move, and it keeps the focus.
  for (const kid of [...gone, ...old.values()]) {
    nodeOf(kid).remove();
    drop(kid);
  }
  let at = made.node.firstChild;
  for (const kid of kids) {
    const node = nodeOf(kid.made);
    if (node === at) at = at.nextSibling;
    else made.node.insertBefore(node, at);
  }
  made.kids = kids;
}

function drop(made) {
  if (made.part) {
    made.part[HOME] = null;
    drop(made.inner);
    made.part.closed();
  } else if (made.kids) {
    for (const kid of made.kids) drop(kid.made);
  }
}

// ---- attributes ----

function setAll(node, before, after) {
  if (after.type !== before.type && after.type !== undefined) set(node, 'type', after.type, before.type);
  for (const name of Object.keys(before)) if (!(name in after)) set(node, name, undefined, before[name]);
  for (const name of Object.keys(after)) if (name !== 'type') set(node, name, after[name], before[name]);
}

function set(node, name, value, before) {
  if (EVENTS.has(name)) {
    if (value !== before) listen(node, name.slice(2), value);
  } else if (name === 'key') {
    // Only for finding it again.
  } else if (name === 'ref') {
    if (before === undefined) later.push(() => value(node));
  } else if (name === 'focus') {
    if (value && !before) later.push(() => focusOn(node));
  } else if (name === 'initial') {
    if (before === undefined) node.value = value;
  } else if (name === 'value') {
    if (node.value !== value) node.value = value ?? '';
  } else if (name === 'checked') {
    node.checked = Boolean(value);
  } else if (FLAGS.has(name)) {
    if (Boolean(value) !== Boolean(before)) node.toggleAttribute(name, Boolean(value));
  } else if (value === before) {
    // Nothing to do.
  } else if (name === 'href' || name === 'src') {
    const fits = name === 'href' ? OWN_LINK.test(value) : OWN_PICTURE.test(value) || DATA_PICTURE.test(value);
    if (!fits) throw new Error(`This address is not allowed for ${name}.`);
    node.setAttribute(name, value);
  } else if (PLAIN.has(name) || /^(?:aria|data)-[a-z-]+$/.test(name)) {
    if (value === null || value === undefined || (value === false && !name.startsWith('aria-'))) node.removeAttribute(name);
    else node.setAttribute(name, String(value));
  } else {
    throw new Error(`The attribute ${name} is not allowed.`);
  }
}

/** The address of a picture that the program drew. In an <img> nothing in it can run or load anything. */
export function pictureAddress(svg) {
  const bytes = new TextEncoder().encode(svg);
  let text = '';
  for (const byte of bytes) text += String.fromCharCode(byte);
  return `data:image/svg+xml;base64,${btoa(text)}`;
}

// ---- actions ----

const handlers = new WeakMap();
const busy = new WeakSet();

function listen(node, event, handler) {
  let all = handlers.get(node);
  if (!all) handlers.set(node, (all = new Map()));
  if (!all.has(event)) node.addEventListener(event, (happened) => answer(node, all.get(event), happened));
  all.set(event, handler);
}

/**
 * Run an action of the person. While it works, the button says so and takes no second click. If it fails, the
 * person is told.
 */
function answer(node, handler, event) {
  if (event.type === 'submit') event.preventDefault();
  if (!handler) return;
  const once = event.type === 'click' || event.type === 'submit';
  if (once && busy.has(node)) {
    event.preventDefault();
    return;
  }
  let result;
  try {
    result = handler(event);
  } catch (error) {
    onProblem(error);
    return;
  }
  if (!(result instanceof Promise)) return;
  if (once) {
    busy.add(node);
    node.setAttribute('aria-busy', 'true');
  }
  result.catch((error) => onProblem(error)).finally(() => {
    busy.delete(node);
    node.removeAttribute('aria-busy');
  });
}

/**
 * Many people double-click on everything. The second half of it does nothing, because it can come down on another button
 * that has just moved to this place.
 */
document.addEventListener(
  'click',
  (event) => {
    if (event.detail < 2 || !event.target.closest('button')) return;
    event.preventDefault();
    event.stopPropagation();
  },
  true,
);

// ---- focus ----

const CAN_FOCUS = 'a[href], button, input, select, textarea, summary, [tabindex]';
const isSeen = (node) => node.isConnected && !node.disabled && node.getClientRects().length > 0;

export function focusOn(node) {
  if (!node?.isConnected) return;
  node.focus();
  // In a field, browsers only take care that the cursor can be seen, and not the whole field.
  node.scrollIntoView({ block: 'nearest' });
}

/** Where the focus is, and everything around it that could take it over. */
function focusStops() {
  const active = document.activeElement;
  if (!active || active === document.body) return null;
  const area = active.closest('dialog, main') ?? document.body;
  const all = [...area.querySelectorAll(CAN_FOCUS)];
  return { active, area, all, index: all.indexOf(active) };
}

/** If the control with the focus is gone, the next one gets it. Otherwise a keyboard user would start at the top again. */
function keepFocus(stops) {
  if (!stops) return;
  if (isSeen(stops.active)) {
    if (document.activeElement !== stops.active) stops.active.focus({ preventScroll: true });
    return;
  }
  const { all, index, area } = stops;
  const next =
    all.slice(index + 1).find((node) => node.tabIndex >= 0 && isSeen(node)) ??
    all.slice(0, Math.max(index, 0)).reverse().find(isSeen) ??
    area.querySelector('h1, h2');
  next?.focus({ preventScroll: true });
}
