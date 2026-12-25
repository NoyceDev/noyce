export type JakeDeviceKey = { generation: number; secret: string; names: string };
export type JakeDeviceId = { id: string; key: string };
/** A device as a list names it. */
export type JakeDeviceMember = JakeDeviceId & { kind: string; name: string };
export type JakeDeviceRow = JakeDeviceId & { kind?: string; name?: string; tag?: string; answer?: string | null; answered_by?: string | null; answered_generation?: number | null; memory?: string | null };
export type JakeDeviceList = { version: number; generation: number; format: number; sealed: string };
/** The person's account, as far as a phone or browser needs it. It writes one thing: its own waiting row. */
export type JakeDeviceCloud = {
  /** Lists a device that waits. It only adds, and throws when the account did not take it. */
  list(row: JakeDeviceRow): Promise<void>;
  device(id: string): Promise<JakeDeviceRow | null>;
  keys(id: string): Promise<{ generation: number; sender: string | null; sealed: string }[]>;
  /** The key generation the account calls current and the sealed list of devices. Null when it has no Jake. */
  account(): Promise<{ generation: number; list: JakeDeviceList | null } | null>;
  /** The closing list of a key generation that ended, if the account has it. */
  closed(generation: number): Promise<{ format: number; sealed: string } | null>;
};
/** What a device remembers of the last list it took, so an older one is not taken after it. */
export type JakeDeviceSeen = { version: number; generation: number; digest: string };
export type JakeDeviceNumbers = { computer: string; phone: string };
/** What a device knows of another one, from the first time it saw it, and what the list calls it now when that differs. */
export type JakeDeviceKnown = { key: string; kind: string; name: string; first_seen: number; renamed?: { name: string; kind: string; since: number } };
export type JakeDeviceMemory = Record<string, JakeDeviceKnown>;
/** One device the person is asked about before a removal, as this device knows it. */
export type JakeDeviceStaying = JakeDeviceMember & { first_seen: number | null; since: boolean; renamed: JakeDeviceKnown['renamed'] | null };
/** What a phone or browser remembers of Jake's key. */
/** How long this device has had its newest key, in seconds, and when that was counted last. */
export type JakeDeviceHad = { generation: number; seconds: number; at: number };
export type JakeDeviceKept = { keys: JakeDeviceKey[]; approver?: JakeDeviceId; members?: JakeDeviceMember[]; seen?: JakeDeviceSeen; known?: JakeDeviceMemory; listed?: boolean; floor?: number; had?: JakeDeviceHad };
export type JakeDeviceFollowed = { removed?: undefined; keys: JakeDeviceKey[]; members?: JakeDeviceMember[]; seen?: JakeDeviceSeen; known: JakeDeviceMemory; listed: boolean; floor: number; had?: JakeDeviceHad; cannot: boolean; said: string | null };
type Send = (request: { op: string } & Record<string, unknown>) => Promise<{ nonce?: string; sealed?: string } | null | undefined>;
type Local = { privateKey: CryptoKey | Uint8Array; publicHex: string };
export declare const HOLDS: number;
export declare const WRONG_ANSWER: string;
export declare const NOT_THE_COMPUTER: string;
export declare const OLDER_LIST: string;
export declare const NOT_OURS: string;
export declare const OTHER_KEY: string;
export declare function deviceId(key: string): Promise<string>;
export declare function newCode(bytes?: Uint8Array): Promise<string>;
export declare function readCode(typed: string): Promise<string | null>;
export declare function tag(shown: string, account: string, device: JakeDeviceId): Promise<string>;
export declare function answer(shown: string, account: string, device: JakeDeviceId, approver: JakeDeviceId, generation: number): Promise<string>;
export declare function openKey(local: Local, me: string, account: string, sender: JakeDeviceId, row: { generation: number; sealed: string }): Promise<JakeDeviceKey>;
export declare function openNote(local: Local, me: string, account: string, sender: JakeDeviceId, sealed: unknown): Promise<unknown>;
export declare function sealFor(side: 'ask' | 'reply', key: JakeDeviceKey, account: string, numbers: JakeDeviceNumbers, text: string, salt?: Uint8Array): Promise<string>;
export declare function openFrom(side: 'ask' | 'reply', key: JakeDeviceKey, account: string, numbers: JakeDeviceNumbers, sealed: unknown): Promise<string>;
export declare function askSealed(send: Send, key: JakeDeviceKey, account: string, inside: Record<string, unknown>): Promise<Record<string, unknown>>;
export declare function take(known: JakeDeviceMemory, devices: JakeDeviceMember[], now?: number): { members: JakeDeviceMember[]; known: JakeDeviceMemory };
export declare function inherit(known: JakeDeviceMemory, handed: unknown): Promise<JakeDeviceMemory>;
export declare function staying(known: JakeDeviceMemory, confirm: unknown, me: string): Promise<JakeDeviceStaying[]>;
export declare function listUnder(account: string, key: JakeDeviceKey, row: JakeDeviceList | null, seen?: JakeDeviceSeen): Promise<{ devices: JakeDeviceMember[]; floor: number; seen: JakeDeviceSeen } | null>;
export declare function follow(cloud: JakeDeviceCloud, account: string, me: JakeDeviceId, local: Local, kept: JakeDeviceKept, now?: number): Promise<JakeDeviceFollowed | { removed: true }>;
export declare function keysFrom(cloud: JakeDeviceCloud, account: string, me: string, local: Local, approver: JakeDeviceId): Promise<JakeDeviceKey[]>;
export declare function ask(cloud: JakeDeviceCloud, account: string, me: JakeDeviceRow, shown: string): Promise<void>;
export declare function answered(cloud: JakeDeviceCloud, account: string, me: JakeDeviceRow, local: Local, shown: string, now?: number): Promise<{ approver: JakeDeviceId; keys: JakeDeviceKey[]; known: JakeDeviceMemory; alone_since: number | null } | null>;
export declare const count: (it: unknown) => boolean;
export declare const hex: (bytes: Uint8Array) => string;
export declare const unhex: (text: string) => Uint8Array;
export declare const mac: (key: Uint8Array, text: string) => Promise<Uint8Array>;
export declare const lock: (secret: string, place: string, text: string, salt: Uint8Array) => Promise<string>;
export declare const unlock: (secret: string, place: string, sealed: unknown) => Promise<string>;
