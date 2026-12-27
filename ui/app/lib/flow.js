// Some things take the whole window for a while, for example setting up this computer again. Any screen can begin one of
// them, and main.js shows it.

let start = () => {};

export function whenBegun(show) {
  start = show;
}

/** 'again', 'move', 'regain' or 'renew', see main.js. */
export const begin = (what) => start(what);
