// The look (light or dark) and the language, as chosen in the settings.

import { languageNow, useLanguage } from './text.js';
import { LANGUAGES } from '../strings/languages.js';

// Only for the screen. On paper it is always black on white.
const DARK = new Map([
  ['system', 'screen and (prefers-color-scheme: dark)'],
  ['dark', 'screen'],
  ['light', 'not all'],
]);

let drawAgain = () => {};

/** Everything on the page has to be drawn again when the language is a different one. */
export function whenLanguageChanges(callback) {
  drawAgain = callback;
}

/** Take over the settings. All dark colours are in one stylesheet, which is switched on or off here. */
export async function useSettings({ theme, language }) {
  document.getElementById('dark').media = DARK.get(theme) ?? DARK.get('system');
  if (language === languageNow() || !Object.hasOwn(LANGUAGES, language)) return;
  await useLanguage(language);
  drawAgain();
}

/** The first language of the person that the app knows. For the time before anything is set up. */
export const likelyLanguage = () =>
  navigator.languages.map((code) => code.split('-')[0]).find((code) => Object.hasOwn(LANGUAGES, code)) ?? 'en';
