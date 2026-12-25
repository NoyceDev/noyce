// Jake over Remote once he is in the account. A computer that has his key answers what is his
// only sealed with that key (crates/daemon/src/jake/sealed.rs): being signed in, which is all
// Remote asks, is not enough. So this device, when it has his key, seals every request about him
// for a session of its link and opens the answer itself. The key stays in memory, each request
// is sealed once, and only the first one of a link costs one more trip (the session).
//
// A device that has his key never asks about him in the open. Whoever sits in the connection
// could otherwise answer "no key here" and read what is written to him. The same holds for the
// key his words in a notification are sealed for: it is a key of this device's own for that
// (lib/push-key.ts), and it goes to a computer only sealed with his key.
import { keyTag, numberOf, openAnswer, sealRequest } from '../../lib/jake-remote.mjs';
import { ownKey, type JakeOwnKey } from './jake-devices';
import { CommandError, type Reply } from './source';

/** Said in place of the conversation, and in his settings above the code, on a device that has no key of his. */
export const NEEDS_KEY = 'Only your devices that have Jake\u2019s key can read him. To add this one, show a code under Computers and phones in Jake\u2019s settings on this device, and type it on a computer that has him.';
const TOLD = 'noyce.jake.needs-key-told';
/** Whether this device was told before that it needs his key. It is told once without being asked. */
export function toldNeedsKey(): boolean {
  try {
    if (localStorage.getItem(TOLD) === '1') return true;
    localStorage.setItem(TOLD, '1');
  } catch { /* Told again next time. */ }
  return false;
}
/** The computer answered, and it is none of his. */
export const NOT_HIS_COMPUTER = 'This computer does not have Jake\u2019s key, so nothing is asked of it about him. On that computer, open Settings, Jake, Computers and phones.';
const BEHIND = 'Jake\u2019s key changed and this device does not have the new one yet. In Jake\u2019s settings here, look at Computers and phones.';
const NOT_THE_COMPUTER = 'What answered did not have Jake\u2019s key. Nothing of it was taken. Try again.';

/** How long "this computer has no key of his" is believed before it is asked again. */
const AGAIN_MS = 15_000;
/** His conversation, as a chat that files belong to. */
const HIS = 'jake';

type Request = Record<string, unknown>;
/** Sends one request as it is and resolves with its answer; rejects with CommandError on a refusal. */
export type Raw = (value: Request, type: string, timeoutMs?: number) => Promise<Reply>;
type Session = { id: string; prefix: string; count: number; generation: number };

/** What goes sealed from a device that has his key, as `covers` in crates/daemon/src/jake/sealed.rs. */
export function isJakes(value: Request): boolean {
  switch (value.type) {
    case 'jake': return value.op !== 'open' && value.op !== 'sealed';
    case 'approvals': case 'approval': case 'activity_feed': case 'notices': return true;
    case 'upload_attachment': case 'repo_file': case 'read_document': case 'read_media': return value.session_id === HIS;
    default: return false;
  }
}

/** Only his. The lists are every chat's too, and are asked in the open where there is no session. */
const onlyHis = (value: Request) => value.type === 'jake' || value.session_id === HIS;
const codeOf = (error: unknown) => (error instanceof CommandError && typeof error.reply.code === 'string' ? error.reply.code : '');
const hex = (bytes: Uint8Array) => Array.from(bytes, (byte) => byte.toString(16).padStart(2, '0')).join('');

export type JakeSealedDeps = {
  /** Which computer the link goes to. A session belongs to one. */
  host(): string;
  /** This device's keys of his; with `look` it follows the account to the newest first. */
  ownKey?: (look: boolean) => Promise<JakeOwnKey | null>;
  /**
   * This device's key for what he writes in a notification, made for the key of his that
   * `madeFor` names (null: this device has none, and forgets what it made). Answers null where it
   * shows no notifications. The key leaves this device only sealed with that key of his.
   */
  pushKey?: (madeFor: string | null) => Promise<string | null>;
  now?: () => number;
};

export class JakeSealed {
  private readonly deps: Required<JakeSealedDeps>;
  private key: JakeOwnKey | null = null;
  private reading: Promise<JakeOwnKey | null> | null = null;
  private sessions = new Map<string, Promise<Session | null>>();
  private none = new Map<string, number>();

  constructor(deps: JakeSealedDeps) {
    this.deps = { ownKey, pushKey: () => Promise.resolve(null), now: () => Date.now(), ...deps };
  }

  /** Signed out, or his keys on this device changed: nothing of before is used. */
  forget(): void {
    this.key = null;
    this.sessions.clear();
    this.none.clear();
  }

  /**
   * This device's keys, from memory once it has one. Without one it reads what it keeps every
   * time: a device may have let it in a moment ago, and from then on nothing of him is asked in
   * the open.
   */
  private mine(look = false): Promise<JakeOwnKey | null> {
    if (!look && this.key?.keys.length) return Promise.resolve(this.key);
    this.reading ??= this.deps.ownKey(look).catch(() => this.key).then((key) => {
      if (key?.keys.at(-1)?.generation !== this.key?.keys.at(-1)?.generation) this.sessions.clear();
      this.key = key;
      this.reading = null;
      return key;
    });
    return this.reading;
  }

  /** The session of this link, asked for once. Null when the computer has no key of his. */
  private session(raw: Raw, generation: number, first: Request): Promise<Session | null> {
    const host = this.deps.host();
    if (this.deps.now() - (this.none.get(host) ?? -Infinity) < AGAIN_MS) return Promise.resolve(null);
    let open = this.sessions.get(host);
    if (!open) {
      open = raw({ type: 'jake', op: 'open' }, 'jake').then((reply) => {
        if (typeof reply.session !== 'string') { this.none.set(host, this.deps.now()); this.sessions.delete(host); return null; }
        this.none.delete(host);
        // Under this key of his the computer has no key for his notifications yet.
        if (first.op !== 'push_key') queueMicrotask(() => { void this.hand(raw).catch(() => undefined); });
        return { id: reply.session, prefix: hex(crypto.getRandomValues(new Uint8Array(8))), count: 0, generation };
      });
      this.sessions.set(host, open);
      // Not reached: the next request asks again.
      open.catch(() => { if (this.sessions.get(host) === open) this.sessions.delete(host); });
    }
    return open;
  }

  /**
   * Gives the computer this device's key for what he writes in a notification, sealed with his
   * key and naming which of his keys it was made for: a computer takes it for no other. Nothing
   * is sent by a device without his key, or to a computer without it.
   */
  private async hand(raw: Raw, again = true): Promise<void> {
    const key = await this.mine();
    const newest = key?.keys.at(-1);
    const own = await this.deps.pushKey(key && newest ? await keyTag(newest, key.owner) : null);
    if (!newest || !own) return;
    try {
      await this.run({ type: 'jake', op: 'push_key', key: own, generation: newest.generation }, 'jake', undefined, raw, false);
    } catch (error) {
      // His key went on meanwhile: the key for the next one is another, and it is that one's turn.
      if (again && this.key?.keys.at(-1)?.generation !== newest.generation) return this.hand(raw, false);
      throw error;
    }
  }

  /**
   * Answers a request about Jake, or null for one that is not his (it is then sent as every other).
   * `raw` sends one request as it is.
   */
  ask(value: Request, type: string, timeoutMs: number | undefined, raw: Raw): Promise<Reply> | null {
    // The key for every chat's notifications goes as it always did. His own goes beside it.
    if (value.type === 'push_key') void this.hand(raw).catch(() => undefined);
    return isJakes(value) ? this.run(value, type, timeoutMs, raw, true) : null;
  }

  private async run(value: Request, type: string, timeoutMs: number | undefined, raw: Raw, again: boolean): Promise<Reply> {
    const key = await this.mine();
    const newest = key?.keys.at(-1);
    if (!key || !newest) {
      // No key of his here. A computer that has one says how to be let in; any other answers as before.
      return raw(value, type, timeoutMs).catch((error: unknown) => {
        throw codeOf(error) === 'jake_key_needed' ? new Error(NEEDS_KEY) : error;
      });
    }
    const session = await this.session(raw, newest.generation, value);
    if (!session) {
      if (onlyHis(value)) throw new Error(NOT_HIS_COMPUTER);
      return raw(value, type, timeoutMs);
    }
    const numbers = { computer: session.id, phone: numberOf(session.prefix, session.count += 1) };
    const sealed = await sealRequest(newest, key.owner, numbers, value);
    let reply: Reply;
    try {
      reply = await raw(sealed, 'jake', timeoutMs);
    } catch (error) {
      const code = codeOf(error);
      const host = this.deps.host();
      // Refused before anything was done with it, so asking once more does nothing twice.
      if (code === 'jake_session' || code === 'jake_key_behind' || code === 'jake_key_needed') this.sessions.delete(host);
      if (code === 'jake_session' && again) return this.run(value, type, timeoutMs, raw, false);
      if (code === 'jake_key_behind') {
        // A device was removed and the key went on: this one follows, or it is the one that went.
        const next = await this.mine(true);
        if (!next?.keys.length) throw new Error(NEEDS_KEY);
        if (again && next.keys.at(-1)!.generation > newest.generation) return this.run(value, type, timeoutMs, raw, false);
        throw new Error(BEHIND);
      }
      if (code === 'jake_key_needed') throw new Error(NOT_THE_COMPUTER);
      throw error;
    }
    let inside: Reply;
    try {
      inside = await openAnswer(newest, key.owner, numbers, reply) as Reply;
    } catch {
      throw new Error(NOT_THE_COMPUTER);
    }
    if (inside.type === 'error') throw new CommandError(inside);
    return inside;
  }
}
