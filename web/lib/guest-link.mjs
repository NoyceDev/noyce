// The browser of a guest: somebody the owner of a computer lets see chosen chats. It meets the
// computer in a room at the relay, which carries only sealed frames.
import { createChannel, generateKeyPair } from './remote-crypto.mjs';

const encoder = new TextEncoder();
const decoder = new TextDecoder();
const HELLO_MS = 1_000;
const ANSWER_MS = 30_000;

/** What the part of an invitation behind the `#` holds, or null. A used one has no secret left. */
export function parseInvitation(hash) {
  const parts = String(hash || '').replace(/^#/, '').split('.');
  const [room, key, secret] = parts;
  if (!/^[0-9a-f]{32}$/.test(room || '')) return null;
  if (parts.length === 1) return { room, key: '', secret: '' };
  if (parts.length !== 3 || !/^[0-9a-f]{64}$/.test(key) || !/^[0-9a-f]{64}$/.test(secret)) return null;
  return { room, key, secret };
}

/**
 * One guest's connection. `state` is `connecting`, `offline` (it tries again by itself), or what the
 * computer says: `asking`, `in`, `refused`, `ended`. The last two are final.
 */
export class GuestLink {
  /** @param {{ relay: string, room: string, key: string, keys: object, secret?: string, name?: string, onState: (state: object) => void, onNews?: () => void, socket?: typeof WebSocket }} options */
  constructor(options) {
    this.options = options;
    this.waiting = new Map();
    this.closed = false;
    this.tries = 0;
    this.id = crypto.randomUUID().replaceAll('-', '');
    this.used = !options.secret;
    this.told = { state: 'connecting' };
    this.open();
  }

  say(state) {
    this.told = state;
    this.options.onState(state);
  }

  open() {
    if (this.closed) return;
    const { relay, room, key, keys } = this.options;
    const Socket = this.options.socket || WebSocket;
    const ws = new Socket(`${relay}/${room}?role=phone&id=${this.id}`);
    ws.binaryType = 'arraybuffer';
    this.ws = ws;
    let channel;
    let hello;
    let parts = '';
    // One frame after the other: each can only be opened after the one before it.
    let turn = Promise.resolve();
    const plain = (value) => { if (ws.readyState === 1) ws.send(encoder.encode(JSON.stringify(value))); };
    this.send = (value) => {
      const sent = turn.then(async () => plain(await channel.seal(value)));
      turn = sent.catch(() => ws.close());
      return sent;
    };
    ws.onopen = () => {
      const greet = () => plain({ type: 'hello', public_key: keys.publicHex });
      greet();
      hello = setInterval(greet, HELLO_MS);
    };
    ws.onmessage = ({ data }) => {
      if (typeof data === 'string') return;
      turn = turn.then(async () => {
        const frame = JSON.parse(decoder.decode(data));
        if (!channel) {
          if (frame.type !== 'challenge' || typeof frame.nonce !== 'string') throw new Error('Unexpected frame');
          clearInterval(hello);
          channel = await createChannel(keys, key, `${room}:${frame.nonce}`, 'phone');
          this.code = channel.verifyCode;
          plain(await channel.seal(this.used
            ? { type: 'guest_back' }
            : { type: 'guest_join', secret: this.options.secret, name: this.options.name }));
          return;
        }
        // The computer answers a hello that crossed its challenge only once.
        const part = await channel.open(frame);
        parts += part.data;
        if (!part.final) return;
        const message = JSON.parse(parts);
        parts = '';
        this.hear(message);
      }).catch(() => ws.close());
    };
    ws.onclose = () => {
      clearInterval(hello);
      for (const { reject } of this.waiting.values()) reject(new Error('The connection was lost. Try again.'));
      this.waiting.clear();
      if (this.closed) return;
      if (this.told.state !== 'connecting' && this.told.state !== 'offline') this.last = this.told;
      this.say({ ...this.last, state: 'offline' });
      this.tries += 1;
      this.timer = setTimeout(() => this.open(), Math.min(15_000, 500 * 2 ** Math.min(this.tries, 5)));
    };
  }

  hear(message) {
    if (message.type === 'guest_state') {
      this.tries = 0;
      const { type: _type, ...state } = message;
      // From here on this browser is known by its key; the link has done its work.
      if (state.state === 'asking' || state.state === 'in') this.used = true;
      if (state.state === 'refused' || state.state === 'ended') this.close();
      this.say({ ...state, code: this.code });
      return;
    }
    if (message.type === 'guest_changed') { this.options.onNews?.(); return; }
    const waiting = this.waiting.get(message.request_id);
    if (!waiting) return;
    this.waiting.delete(message.request_id);
    clearTimeout(waiting.timer);
    if (message.type === 'error') waiting.reject(new Error(message.message || 'This did not work. Try again.'));
    else waiting.resolve(message);
  }

  /** Asks the computer something and gives its answer. */
  ask(type, fields = {}) {
    if (this.closed || this.told.state !== 'in') return Promise.reject(new Error('Not connected. Try again in a moment.'));
    const request_id = crypto.randomUUID();
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        this.waiting.delete(request_id);
        reject(new Error('The computer did not answer. Try again.'));
      }, ANSWER_MS);
      this.waiting.set(request_id, { resolve, reject, timer });
      this.send({ ...fields, type, request_id }).catch(reject);
    });
  }

  close() {
    this.closed = true;
    clearTimeout(this.timer);
    this.ws?.close();
  }
}

// ---------- What this browser keeps ----------

function store(mode, run) {
  return new Promise((resolve, reject) => {
    const open = indexedDB.open('noyce-guest', 1);
    open.onupgradeneeded = () => open.result.createObjectStore('room', { keyPath: 'room' });
    open.onerror = () => reject(open.error);
    open.onsuccess = () => {
      const db = open.result;
      const tx = db.transaction('room', mode);
      const request = run(tx.objectStore('room'));
      tx.oncomplete = () => { db.close(); resolve(request?.result); };
      tx.onerror = tx.onabort = () => { db.close(); reject(tx.error); };
    };
  });
}

/** The key this browser has for a room. It cannot be read out of the browser where that is supported. */
export const keptRoom = (room) => store('readonly', (rooms) => rooms.get(room)).catch(() => undefined);
export const forgetRoom = (room) => store('readwrite', (rooms) => rooms.delete(room)).catch(() => undefined);
/** Makes and keeps a key for a room, before its link is used: a used link with no key is lost. */
export async function keepRoom(room, key, name, secret) {
  const kept = { room, key, name, secret, keys: await generateKeyPair() };
  await store('readwrite', (rooms) => rooms.put(kept));
  return kept;
}
/** The link did its work: from here on the key alone opens the room.
 * @param {{ room: string, secret?: string }} kept */
export const secretUsed = ({ secret: _secret, ...kept }) => store('readwrite', (rooms) => rooms.put(kept)).catch(() => undefined);
