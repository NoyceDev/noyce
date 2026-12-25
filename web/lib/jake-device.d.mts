export type JakeDeviceKey = { generation: number; secret: string; names: string };
export type JakeDeviceId = { id: string; key: string };
export type JakeDeviceRow = JakeDeviceId & { kind?: string; name?: string; tag?: string; answer?: string | null; answered_by?: string | null; answered_generation?: number | null };
/** The person's account, as far as a waiting device needs it. */
export type JakeDeviceCloud = {
  list(row: JakeDeviceRow): Promise<void>;
  unlist(id: string): Promise<void>;
  device(id: string): Promise<JakeDeviceRow | null>;
  keys(id: string): Promise<{ generation: number; sender: string | null; sealed: string }[]>;
  /** The sealed list of devices and the last one of the key before, where the account has them. */
  lists(): Promise<(JakeDeviceList | null)[]>;
};
export type JakeDeviceList = { version: number; generation: number; format: number; sealed: string };
/** What a device remembers of the last list it took, so an older one is not taken after it. */
export type JakeDeviceSeen = { version: number; generation: number; digest: string };
export type JakeDeviceNumbers = { computer: string; phone: string };
/** What a phone or browser remembers of Jake's key. */
export type JakeDeviceKept = { keys: JakeDeviceKey[]; approver?: JakeDeviceId; members?: JakeDeviceId[]; seen?: JakeDeviceSeen };
type Send = (request: { op: string } & Record<string, unknown>) => Promise<{ nonce?: string; sealed?: string } | null | undefined>;
type Local = { privateKey: CryptoKey | Uint8Array; publicHex: string };
export declare const HOLDS: number;
export declare const WRONG_ANSWER: string;
export declare const NOT_THE_COMPUTER: string;
export declare const OLDER_LIST: string;
export declare const NOT_OURS: string;
export declare function newCode(bytes?: Uint8Array): Promise<string>;
export declare function readCode(typed: string): Promise<string | null>;
export declare function tag(shown: string, account: string, device: JakeDeviceId): Promise<string>;
export declare function answer(shown: string, account: string, device: JakeDeviceId, approver: JakeDeviceId, generation: number): Promise<string>;
export declare function openKey(local: Local, me: string, account: string, sender: JakeDeviceId, row: { generation: number; sealed: string }): Promise<JakeDeviceKey>;
export declare function sealFor(side: 'ask' | 'reply', key: JakeDeviceKey, account: string, numbers: JakeDeviceNumbers, text: string, salt?: Uint8Array): Promise<string>;
export declare function openFrom(side: 'ask' | 'reply', key: JakeDeviceKey, account: string, numbers: JakeDeviceNumbers, sealed: unknown): Promise<string>;
export declare function askSealed(send: Send, key: JakeDeviceKey, account: string, inside: Record<string, unknown>): Promise<Record<string, unknown>>;
export declare function listUnder(cloud: JakeDeviceCloud, account: string, key: JakeDeviceKey, seen?: JakeDeviceSeen): Promise<{ devices: JakeDeviceId[]; seen: JakeDeviceSeen } | null>;
export declare function follow(cloud: JakeDeviceCloud, account: string, me: JakeDeviceId, local: Local, kept: JakeDeviceKept): Promise<(JakeDeviceKept & { removed?: undefined }) | { removed: true }>;
export declare function keysFrom(cloud: JakeDeviceCloud, account: string, me: string, local: Local, approver: JakeDeviceId): Promise<JakeDeviceKey[]>;
export declare function ask(cloud: JakeDeviceCloud, account: string, me: JakeDeviceRow, shown: string): Promise<void>;
export declare function answered(cloud: JakeDeviceCloud, account: string, me: JakeDeviceId, local: Local, shown: string): Promise<{ approver: JakeDeviceId; keys: JakeDeviceKey[] } | null>;
