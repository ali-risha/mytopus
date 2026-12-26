// The only file that knows how to reach the Mytopus program. What can be asked is in docs/app-api.md.
//
// In the desktop app the requests go through Tauri. In the page that `mytopus ui` opens in a browser, they go to the
// small server that opened it, with a password that came once in the address.

const PASSWORD = 'mytopus-page';
const IN_ADDRESS = /^#token=([\w.~+/=-]+)$/;

const desktop = window.__TAURI__?.core ?? null;

/**
 * Something that did not work. `code`, `message` and `hint` are from the program. Two codes are made here: `gone` when
 * the program does not answer, and `closed` when this page has no password. They have no message.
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

/** Take the password out of the address at once, so that nobody can read or copy it there. */
function takePassword() {
  const found = IN_ADDRESS.exec(location.hash);
  try {
    if (found) {
      history.replaceState(null, '', location.pathname);
      sessionStorage.setItem(PASSWORD, found[1]);
    }
    return sessionStorage.getItem(PASSWORD) ?? '';
  } catch {
    // The browser keeps nothing. Then the page works until it is loaded again.
    return found?.[1] ?? '';
  }
}

let password = '';
if (!desktop) {
  password = takePassword();
  // An address with a new password can also be opened in a page that is already there.
  window.addEventListener('hashchange', () => {
    password = takePassword() || password;
  });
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
  if (!password) throw new Problem('closed');
  let answer;
  try {
    answer = await fetch(`/api/${method}`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json', 'X-Mytopus-Token': password },
      body: JSON.stringify(params),
      cache: 'no-store',
      credentials: 'omit',
      redirect: 'error',
    });
  } catch {
    throw new Problem('gone');
  }
  const body = await answer.json().catch(() => null);
  if (answer.ok) return body;
  const problem = asProblem(body);
  throw (answer.status === 401 || answer.status === 403) && !problem.message ? new Problem('closed') : problem;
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
