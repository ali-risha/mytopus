// The only file that knows how to reach the Mytopus program. What can be asked is in docs/app-api.md.
//
// In the desktop app the requests go through Tauri. The page that `mytopus ui` opens in a browser asks the small server
// that it came from. After the program has ended, somebody else who uses this computer could listen at the same address.
// So each side proves with everything it says that it knows the key of this page, and the key itself is never sent. The
// other side of this is crates/cli/src/page.rs.

const KEY = 'mytopus-page';
const IN_ADDRESS = /^#code=(\w+)$/;

const desktop = window.__TAURI__?.core ?? null;

/**
 * Something that did not work. `code`, `message` and `hint` are from the program. Three codes are made here, and have no
 * message: `gone` when nobody answers, `closed` when this page has no key, and `over` when somebody else answered.
 */
export class Problem extends Error {
  constructor(code, message = '', hint = null) {
    super(message);
    this.code = code;
    this.hint = hint;
  }
}

function asProblem(error) {
  if (error && typeof error.code === 'string' && typeof error.message === 'string') {
    return new Problem(error.code, error.message, typeof error.hint === 'string' ? error.hint : null);
  }
  return new Problem('internal');
}

// ---- proofs ----

const utf8 = new TextEncoder();
const hex = (data) => Array.from(new Uint8Array(data), (byte) => byte.toString(16).padStart(2, '0')).join('');
const digest = async (data) => hex(await crypto.subtle.digest('SHA-256', data));
const random = () => hex(crypto.getRandomValues(new Uint8Array(32)));

/** What only somebody who knows the secret can say about these lines. */
async function prove(secret, ...lines) {
  const key = await crypto.subtle.importKey('raw', utf8.encode(secret), { name: 'HMAC', hash: 'SHA-256' }, false, ['sign']);
  return hex(await crypto.subtle.sign('HMAC', key, utf8.encode(lines.join('\n'))));
}

// ---- what this page knows ----

let code = ''; // from the address, until it is traded for the key
let trade = null; // while that happens
let key = '';
let isOver = false; // somebody else answered, so nothing is sent any more
let tellOver = () => {};

/** Without a value: forget it. The key stays when the page is loaded again, and no other page can read it. */
function keep(value) {
  key = value;
  try {
    if (value) sessionStorage.setItem(KEY, value);
    else sessionStorage.removeItem(KEY);
  } catch {
    // The browser keeps nothing. Then the page works until it is loaded again.
  }
}

/** Take the code out of the address at once, so that nobody can read or copy it there. */
function takeCode() {
  const found = IN_ADDRESS.exec(location.hash);
  if (!found) return;
  history.replaceState(null, '', location.pathname);
  code = found[1];
  isOver = false;
}

if (!desktop) {
  try {
    key = sessionStorage.getItem(KEY) ?? '';
  } catch {
    // Then there is no key from before.
  }
  takeCode();
  // A new address can also be opened in the page that is already there.
  window.addEventListener('hashchange', takeCode);
}

/** `tell` is called as soon as somebody else answers in place of the program. */
export function whenOver(tell) {
  tellOver = tell;
}

// ---- requests ----

/** A request with its proof, as fetch() wants it. */
async function seal(secret, path, text, value) {
  const body = utf8.encode(text);
  const hash = await digest(body);
  const headers = {
    'Content-Type': 'application/json',
    'X-Mytopus-Value': value,
    'X-Mytopus-Body': hash,
    'X-Mytopus-Proof': await prove(secret, 'request', value, path, hash),
  };
  return { method: 'POST', headers, body, cache: 'no-store', credentials: 'omit', redirect: 'error' };
}

/** Null if the answer has no proof. `value` is new each time, so that nobody can use an old answer again. */
async function send(secret, path, text, value = random()) {
  const request = await seal(secret, path, text, value);
  // Another request can have found out in the meantime.
  if (isOver) throw new Problem('over');
  let answer;
  let data;
  try {
    answer = await fetch(path, request);
    data = await answer.arrayBuffer();
  } catch {
    throw new Problem('gone');
  }
  const proof = await prove(secret, 'answer', value, answer.status, await digest(data));
  if (answer.headers.get('X-Mytopus-Proof') !== proof) return null;
  return { isFine: answer.ok, text: new TextDecoder().decode(data) };
}

/** Each side makes the key out of the code and a random value. After that, the code is worth nothing any more. */
async function getKey() {
  const used = code;
  const value = random();
  const answer = await send(used, '/key', '', value);
  if (code === used) code = '';
  // An address that was used before is no reason to forget a key that works.
  if (answer) keep(await prove(used, 'key', value));
}

async function ask(path, text) {
  if (!key) throw new Problem(isOver ? 'over' : 'closed');
  const answer = await send(key, path, text);
  if (answer) return answer;
  isOver = true;
  keep('');
  tellOver();
  throw new Problem('over');
}

/** Ask the program. Fails with a Problem. */
export async function call(method, params = {}) {
  if (desktop) {
    try {
      return await desktop.invoke('call', { method, params });
    } catch (error) {
      throw asProblem(error);
    }
  }
  if (code) {
    // The screens ask for several things at once, but the code works only once.
    trade ??= getKey().finally(() => {
      trade = null;
    });
    await trade;
  }
  const text = JSON.stringify(params);
  // The program can have ended a moment ago. What the person typed only goes to somebody who has just given a proof.
  if (text !== '{}') await ask('/hello', '');
  const answer = await ask(`/api/${method}`, text);
  let value = null;
  try {
    value = JSON.parse(answer.text);
  } catch {
    // Only a number came, for example because the request was much too large.
  }
  if (answer.isFine) return value;
  throw asProblem(value);
}

// Before it closes the window, the desktop app asks the page with the first one. Browsers on a phone only have the second.
const CLOSING = ['beforeunload', 'pagehide'];

/**
 * What the program hears when the window is closed, if `isWanted()` is true then. Nobody gets the answer. There is no
 * time left to make a proof at that moment, so it is made here. Returns how to take it back.
 */
export function whenClosed(method, params, isWanted) {
  const path = `/api/${method}`;
  let ready = null;
  let wanted = null;
  const tell = ({ type }) => {
    // Firefox gives up all requests between the two. What was still on its way then must not look like something that
    // did not work, and so the first answer counts.
    if (type === CLOSING[0]) wanted = isWanted();
    if (!(wanted ?? isWanted())) return;
    takeBack();
    if (desktop) {
      desktop.invoke('call', { method, params }).catch(() => null);
    } else if (ready && !isOver) {
      // Reading the answer frees the connection, in case that the window stays open after all.
      fetch(path, { ...ready, keepalive: true })
        .then((answer) => answer.text())
        .catch(() => null);
    }
  };
  const takeBack = () => {
    for (const event of CLOSING) window.removeEventListener(event, tell);
  };
  for (const event of CLOSING) window.addEventListener(event, tell);
  if (!desktop) {
    seal(key, path, JSON.stringify(params), random()).then((request) => {
      ready = request;
    });
  }
  return takeBack;
}

/** Some things only the desktop app can do. */
export const can = { pickFolder: Boolean(desktop), startWithComputer: Boolean(desktop) };

/** Let the person choose a folder. The path, or null. */
export async function pickFolder() {
  const path = await desktop.invoke('pick_folder').catch((error) => {
    throw asProblem(error);
  });
  return typeof path === 'string' ? path : null;
}

/** Whether Mytopus starts with the computer. With `on`, change it first. */
export async function startWithComputer(on = null) {
  return desktop.invoke('start_with_computer', { on }).catch((error) => {
    throw asProblem(error);
  });
}

/** Save a text as a file. True if it was saved, or handed to the browser as a download. */
export async function saveText(name, text) {
  if (desktop) {
    const saved = await desktop.invoke('save_text', { name, text }).catch((error) => {
      throw asProblem(error);
    });
    return saved === true;
  }
  const address = URL.createObjectURL(new Blob([text], { type: 'text/plain;charset=utf-8' }));
  const link = document.createElement('a');
  link.href = address;
  link.download = name;
  link.click();
  setTimeout(() => URL.revokeObjectURL(address), 10_000);
  return true;
}
