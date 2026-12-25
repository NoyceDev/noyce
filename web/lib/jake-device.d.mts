export type JakeDeviceKey = { generation: number; secret: string; names: string };
export type JakeDeviceId = { id: string; key: string };
export type JakeDeviceRow = JakeDeviceId & { kind?: string; name?: string; tag?: string; answer?: string | null; answered_by?: string | null; answered_generation?: number | null };
/** The person's account, as far as a waiting device needs it. */
export type JakeDeviceCloud = {
  list(row: JakeDeviceRow): Promise<void>;
  unlist(id: string): Promise<void>;
  device(id: string): Promise<JakeDeviceRow | null>;
  keys(id: string): Promise<{ generation: number; sender: string | null; sealed: string }[]>;
};
type Local = { privateKey: CryptoKey | Uint8Array; publicHex: string };
export declare const HOLDS: number;
export declare const WRONG_ANSWER: string;
export declare function newCode(bytes?: Uint8Array): Promise<string>;
export declare function readCode(typed: string): Promise<string | null>;
export declare function tag(shown: string, account: string, device: JakeDeviceId): Promise<string>;
export declare function answer(shown: string, account: string, device: JakeDeviceId, approver: JakeDeviceId, generation: number): Promise<string>;
export declare function openKey(local: Local, me: string, account: string, sender: JakeDeviceId, row: { generation: number; sealed: string }): Promise<JakeDeviceKey>;
export declare function prove(key: JakeDeviceKey, account: string, nonce: string, what: string): Promise<{ nonce: string; generation: number; mac: string }>;
export declare function keysFrom(cloud: JakeDeviceCloud, account: string, me: string, local: Local, approver: JakeDeviceId): Promise<JakeDeviceKey[]>;
export declare function ask(cloud: JakeDeviceCloud, account: string, me: JakeDeviceRow, shown: string): Promise<void>;
export declare function answered(cloud: JakeDeviceCloud, account: string, me: JakeDeviceId, local: Local, shown: string): Promise<{ approver: JakeDeviceId; keys: JakeDeviceKey[] } | null>;
