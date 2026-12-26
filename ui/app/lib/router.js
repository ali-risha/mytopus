// Which screen is open. It is in the address as #/screen/id, so that going back and loading again work.
// Nothing secret is ever put there.

/** { screen, id } of the open address. `id` is null if there is none. */
export function here() {
  const [screen = '', id = ''] = location.hash.replace(/^#\/?/, '').split('/');
  let known = null;
  try {
    known = decodeURIComponent(id) || null;
  } catch {
    // Not one of our addresses.
  }
  return { screen: screen || 'home', id: known };
}

export const linkTo = (screen, id) => (id === undefined || id === null ? `#/${screen}` : `#/${screen}/${encodeURIComponent(id)}`);

export function go(screen, id) {
  location.hash = linkTo(screen, id);
}

/** Change the address without a new step in the history, for example when the open thing is gone. */
export function goInstead(screen, id) {
  history.replaceState(null, '', linkTo(screen, id));
  window.dispatchEvent(new HashChangeEvent('hashchange'));
}

const SOON = 3_000;
let arrivedAt = 0;

/**
 * Whether the person has just come to another screen. True only once: the heading that asks first takes the focus, so
 * that a screen reader starts reading there. When the app opens, nothing takes the focus.
 */
export function justArrived() {
  const isSoon = Date.now() - arrivedAt < SOON;
  arrivedAt = 0;
  return isSoon;
}

let guard = null;
let current = location.hash;

/** `mayLeave` is asked before another screen opens: true, or a promise of true. null takes the question away. */
export function guardWith(mayLeave) {
  guard = mayLeave;
}

export const isGuarded = () => guard !== null;

/** Call `opened` for every new address. */
export function startRouter(opened) {
  current = location.hash;
  window.addEventListener('hashchange', async () => {
    const wanted = location.hash;
    if (guard && wanted !== current) {
      // Stay until the person has decided.
      history.replaceState(null, '', current || location.pathname);
      if (!(await guard())) return;
      guard = null;
      history.pushState(null, '', wanted);
    }
    current = wanted;
    arrivedAt = Date.now();
    opened();
  });
}
