// The languages of the app. For a new one, copy en.js, translate it, and add a line here.
// `dir` is 'rtl' for languages that are written from right to left. A text that is missing is shown in English.

export const LANGUAGES = {
  en: { name: 'English', dir: 'ltr', load: () => import('./en.js') },
};
