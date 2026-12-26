// Choose where the encrypted copy is kept: a drive that was found, another folder, an own server, or only this computer.

import { call, can, pickFolder, Problem } from '../bridge.js';
import { h, Part } from '../lib/dom.js';
import { t } from '../lib/text.js';
import { theirs } from '../lib/theirs.js';
import { button, Field, Fold, newId, note, Tick, toFirstWrong } from '../lib/ui.js';
import { askForServer } from './server.js';

const NOWHERE = 'nowhere';
const FOLDER = 'folder';
const HIGHEST_PORT = 65535;

// The fields of each kind of server, named like in the program. `secret` is the label of its password, if it has one.
const SERVERS = new Map([
  [
    'webdav',
    {
      label: 'place.webdav',
      hint: 'place.webdav.hint',
      secret: 'place.password',
      fields: [
        { name: 'url', label: 'place.url', placeholder: 'https://' },
        { name: 'user', label: 'place.user' },
      ],
    },
  ],
  [
    's3',
    {
      label: 'place.s3',
      hint: 'place.s3.hint',
      secret: 'place.secret_key',
      fields: [
        { name: 'endpoint', label: 'place.endpoint', placeholder: 'https://' },
        { name: 'region', label: 'place.region' },
        { name: 'bucket', label: 'place.bucket' },
        { name: 'prefix', label: 'place.prefix', mayBeEmpty: true },
        { name: 'key_id', label: 'place.key_id' },
      ],
    },
  ],
  [
    'sftp',
    {
      label: 'place.sftp',
      hint: 'place.sftp.hint',
      fields: [
        { name: 'host', label: 'place.host' },
        { name: 'port', label: 'place.port', inputmode: 'numeric' },
        { name: 'user', label: 'place.user' },
        { name: 'path', label: 'place.path' },
      ],
    },
  ],
]);

const isSamePlace = (one, other) =>
  one.type === other.type && Object.keys(one).every((name) => one[name] === other[name]);

/** With such an address, others in the same network could read the password on its way. */
const isUnprotected = (url) => /^\s*http:/i.test(url ?? '');

/**
 * `places` are the drives that were found. `wants` is 'empty' for a new brain, 'brain' for one that is already there,
 * and 'any'. `start` is the place that is chosen at first. Ask take() for the choice.
 */
export class PlacePicker extends Part {
  group = newId();
  wrong = {};
  secret = '';

  constructor(props) {
    super(props);
    const { places, wants, start } = props;
    this.values = { port: '22' };
    const known = start ? places.findIndex(({ place }) => isSamePlace(place, start)) : -1;
    if (known >= 0) {
      this.chosen = known;
    } else if (start) {
      this.chosen = start.type;
      Object.assign(this.values, start, start.port && { port: String(start.port) });
    } else {
      this.chosen = this.safest(places, wants);
    }
  }

  /** What is chosen at first: a drive with a brain or without one, just as it is needed. */
  safest(places, wants) {
    const best = places.findIndex((one) => one.has_brain === (wants === 'brain'));
    if (best >= 0) return best;
    if (wants !== 'brain') return NOWHERE;
    return places.length > 0 ? 0 : FOLDER;
  }

  view({ places, wants, legend }) {
    const isServer = SERVERS.has(this.chosen);
    return h(
      'fieldset',
      {
        class: 'choices',
        ref: (node) => {
          this.node = node;
        },
      },
      h('legend', null, legend),
      places.map((one, index) => this.option(index, theirs(one.label), this.found(one))),
      wants !== 'brain' && this.option(NOWHERE, t('place.nowhere'), t('place.nowhere.hint')),
      this.option(FOLDER, t('place.folder'), t(wants === 'brain' ? 'place.folder.brain' : 'place.folder.hint'), this.chosen === FOLDER && this.folder()),
      h(Fold, {
        label: t('place.server'),
        startOpen: isServer,
        inside: () =>
          h(
            'div',
            { class: 'choices' },
            h('p', { class: 'hint' }, t('place.server.hint')),
            [...SERVERS].map(([type, server]) => this.option(type, t(server.label), t(server.hint), this.chosen === type && this.server(type, server))),
          ),
      }),
    );
  }

  /** What is known about a drive that was found. */
  found({ label, place, has_brain: hasBrain }) {
    return h(
      'span',
      { class: 'meta' },
      theirs(place.type === FOLDER ? place.path : label, 'span', { class: 'path' }),
      hasBrain && h('span', { class: 'flag calm' }, t('place.has_brain')),
    );
  }

  option(value, label, hint, more) {
    return h(Tick, {
      key: value,
      type: 'radio',
      name: this.group,
      label,
      hint,
      more,
      checked: this.chosen === value,
      onchange: () => {
        this.chosen = value;
        this.wrong = {};
        this.props.changed?.();
        this.update();
      },
    });
  }

  folder() {
    return h(Field, {
      ...this.typed('path'),
      label: t('place.folder.path'),
      className: 'path-field',
      after:
        can.pickFolder &&
        button(
          t('pick_folder'),
          async () => {
            const path = await pickFolder();
            if (path === null) return;
            this.values.path = path;
            this.wrong = {};
            this.update();
          },
          { sign: 'folder' },
        ),
    });
  }

  server(type, { fields, secret }) {
    return h(
      'div',
      { class: 'server-fields', key: type },
      fields.map(({ name, label, placeholder, inputmode, mayBeEmpty }) =>
        h(Field, { ...this.typed(name), key: name, label: mayBeEmpty ? t('may_be_empty', { label: t(label) }) : t(label), placeholder, inputmode }),
      ),
      type === 'webdav' &&
        isUnprotected(this.values.url) &&
        h(Tick, {
          label: t('place.http'),
          hint: t('place.http.hint'),
          wrong: this.wrong.http_ok,
          checked: Boolean(this.values.http_ok),
          onchange: (event) => {
            this.values.http_ok = event.target.checked;
            this.wrong = {};
            this.update();
          },
        }),
      secret &&
        h(Field, {
          label: t(secret),
          hint: t('place.secret.hint'),
          type: 'password',
          autocomplete: 'off',
          value: this.secret,
          wrong: this.wrong.secret,
          oninput: (event) => {
            this.secret = event.target.value;
          },
        }),
    );
  }

  /** The properties of a field that holds one of the values. */
  typed(name) {
    return {
      value: this.values[name] ?? '',
      wrong: this.wrong[name],
      autocomplete: 'off',
      autocapitalize: 'off',
      spellcheck: 'false',
      dir: 'ltr',
      oninput: (event) => {
        this.values[name] = event.target.value;
        if (name === 'url') this.update();
      },
    };
  }

  /**
   * What was chosen: { place, secret }. `place` is null for "only on this computer". If something is missing, the answer
   * is null and the page shows what.
   */
  take() {
    if (this.chosen === NOWHERE) return { place: null };
    if (typeof this.chosen === 'number') return { place: this.props.places[this.chosen].place };
    const server = SERVERS.get(this.chosen);
    const fields = server?.fields ?? [{ name: 'path' }];
    this.wrong = {};
    const place = { type: this.chosen };
    for (const { name, mayBeEmpty } of fields) {
      place[name] = (this.values[name] ?? '').trim();
      if (!place[name] && !mayBeEmpty) this.wrong[name] = t('field.empty');
    }
    if (this.chosen === 'webdav') {
      place.http_ok = isUnprotected(place.url) && Boolean(this.values.http_ok);
      if (isUnprotected(place.url) && !place.http_ok) this.wrong.http_ok = t('place.http.wrong');
    }
    if (server?.secret && !this.secret) this.wrong.secret = t('field.empty');
    if ('port' in place && !this.wrong.port) {
      place.port = Number(place.port);
      if (!Number.isInteger(place.port) || place.port < 1 || place.port > HIGHEST_PORT) this.wrong.port = t('place.port.wrong');
    }
    this.update();
    if (Object.keys(this.wrong).length > 0) {
      toFirstWrong(this.node);
      return null;
    }
    return server?.secret ? { place, secret: this.secret } : { place };
  }
}

/** The part of a request that names the place. The password is only in it if there is one. */
export const asRequest = ({ place, secret }) => (secret ? { place, secret } : { place });

/**
 * Look at a place before it is used, and fail if it can't be used. The answer says what is there: 'empty', 'mine' for
 * this brain, or 'other' for another one. The last one is a problem for the program too, but what to do about it is
 * different on each screen. The answer is 'unsure' if it is a new server and the person did not say that it is theirs.
 */
export async function lookAt(choice) {
  const request = asRequest(choice);
  let seen = await call('copy.check', request);
  while (seen.server_keys.length > 0) {
    const trust = await askForServer({ host: choice.place.host, keys: seen.server_keys, problem: seen.problem });
    if (trust === null) return 'unsure';
    seen = await call('copy.check', { ...request, trust });
  }
  const { ok, has_brain: hasBrain, same_brain: isMine, problem } = seen;
  if (hasBrain && !isMine) return 'other';
  if (!ok) throw new Problem(problem?.code ?? 'internal', problem?.message, problem?.hint);
  return hasBrain ? 'mine' : 'empty';
}

/** Read out at once, because it says why the main button did not go on. */
const stop = (message, hint, actions) => h('div', { role: 'alert' }, note('warn', message, hint, actions));

/** Says that there is already a brain that is not this one. */
export const otherBrain = (actions) => stop(t('place.other'), t('place.other.hint'), actions);

/** Says that there is no brain where one was expected. */
export const noBrain = () => stop(t('place.empty'), t('place.empty.hint'));
