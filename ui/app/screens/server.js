// Before a server with SSH is used for the first time, the person has to say that it is really theirs. Another computer
// in between could pretend to be the server. It can't copy the fingerprint of the server, so people compare that.

import { openDialog } from '../lib/dialog.js';
import { h, Part } from '../lib/dom.js';
import { t } from '../lib/text.js';
import { say, theirs } from '../lib/theirs.js';
import { decide, Fold, newId, Tick, toFirstWrong, trouble } from '../lib/ui.js';

// The part of the file name in which a server keeps its key, for each kind of key.
const KEY_FILES = new Map([
  ['ED25519', 'ed25519'],
  ['ECDSA', 'ecdsa'],
  ['RSA', 'rsa'],
]);

/** Shows the fingerprint on the server itself. The program names the kinds, so only known ones get into the command. */
const commandFor = ({ kind }) => KEY_FILES.has(kind) && `ssh-keygen -lf /etc/ssh/ssh_host_${KEY_FILES.get(kind)}_key.pub`;

const nameOf = ({ kind, fingerprint }) => [theirs(kind), ' ', theirs(fingerprint, 'code', { class: 'fingerprint' })];

/**
 * `keys` is what the server shows: { kind, fingerprint }. `problem` is there if it showed something else until now. The
 * answer is the fingerprint that the person compared, or null.
 */
export function askForServer({ host, keys, problem }) {
  return openDialog({
    title: t(problem ? 'server.changed' : 'server.title'),
    inside: ({ close }) => h(ServerQuestion, { host, keys, problem, close }),
  });
}

class ServerQuestion extends Part {
  group = newId();
  // With several keys nothing is chosen at first. Only the one that was compared can be trusted: whoever is in between
  // could show the right key of one kind and an own one of another kind.
  chosen = this.props.keys.length === 1 ? this.props.keys[0].fingerprint : null;
  isMissing = false;

  view({ host, keys, problem, close }) {
    const n = keys.length;
    const commands = keys.map(commandFor).filter(Boolean);
    return h(
      'form',
      {
        class: 'dialog-body',
        onsubmit: () => this.yes(),
        ref: (node) => {
          this.node = node;
        },
      },
      problem && trouble(problem),
      h('p', null, say('server.text', { n, host })),
      n === 1
        ? h('p', null, nameOf(keys[0]))
        : h('fieldset', { class: 'choices' }, h('legend', { class: 'sr' }, t('server.which')), keys.map((key, index) => this.option(key, index === 0))),
      h('p', null, t('server.why')),
      commands.length > 0 &&
        h(Fold, {
          label: t('server.own'),
          inside: () => [
            h('p', null, t('server.own.text', { n: commands.length })),
            h('ul', { class: 'commands', role: 'list' }, commands.map((command) => h('li', { key: command, dir: 'ltr' }, h('code', null, command)))),
          ],
        }),
      h(
        'div',
        { class: 'dialog-foot' },
        decide(t('server.yes'), null, { kind: problem ? 'danger' : 'main', type: 'submit' }),
        decide(t('cancel'), () => close(null), { 'data-first': problem ? '' : null }),
      ),
    );
  }

  option(key, isFirst) {
    const { fingerprint } = key;
    return h(Tick, {
      key: fingerprint,
      type: 'radio',
      name: this.group,
      label: nameOf(key),
      wrong: this.isMissing && isFirst ? t('server.which.missing') : null,
      checked: this.chosen === fingerprint,
      onchange: () => {
        this.chosen = fingerprint;
        this.isMissing = false;
        this.update();
      },
    });
  }

  yes() {
    if (this.chosen !== null) {
      this.props.close(this.chosen);
      return;
    }
    this.isMissing = true;
    this.update();
    toFirstWrong(this.node);
  }
}
