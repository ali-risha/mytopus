// What the program says about itself, asked every few seconds. When something changed, the screens load again what they show.

import { call, whenOver } from '../bridge.js';

const OFTEN = 3_000;
const RARELY = 20_000;

/** `state` is the last answer to `state`, `error` is why there is none right now. */
export const live = { state: null, error: null };

const watchers = new Set();
let timer = null;
let running = null;
let onceMore = false;

/** `changed(isNew)` is called after every answer. `isNew` says whether the stored things changed. Returns how to stop. */
export function watch(changed) {
  watchers.add(changed);
  return () => watchers.delete(changed);
}

async function ask() {
  let isNew = false;
  try {
    const state = await call('state');
    isNew = live.state !== null && (state.revision !== live.state.revision || live.error !== null);
    live.state = state;
    live.error = null;
  } catch (error) {
    live.error = error;
  }
  for (const changed of [...watchers]) changed(isNew);
}

/** Ask now, for example right after an action. */
export function look() {
  if (running) {
    // The answer that is on its way can be older than the action. Then ask once more after it.
    onceMore = true;
    return running;
  }
  clearTimeout(timer);
  running = ask().finally(() => {
    running = null;
    if (onceMore) {
      onceMore = false;
      look();
    } else {
      timer = setTimeout(look, document.hidden ? RARELY : OFTEN);
    }
  });
  return running;
}

/** Do something with the program that changes what is stored, then look at the result. */
export async function act(method, params) {
  const answer = await call(method, params);
  look();
  return answer;
}

whenOver(look);
document.addEventListener('visibilitychange', () => {
  if (!document.hidden && live.state) look();
});
