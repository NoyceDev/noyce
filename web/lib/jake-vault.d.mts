import type { JakeDeviceKey } from './jake-device.mjs';
/** A row of `noyce_jake_items`, its bytes in hex. */
export type JakeItemRow = { name: string; version: number; generation: number; format: number; position: number; deleted: boolean; sealed: string };
/** What a device remembers of an item, so an older copy is noticed. */
export type JakeItemSeen = { version: number; generation: number; digest: string; understood: boolean };
/** What reading a row gave: the content, a deletion, or neither when a newer Noyce wrote it. */
export type JakeItemRead = { seen: JakeItemSeen; name?: string; value?: unknown; with?: number; deleted?: boolean };
/** A message for the computer that runs him, as the account keeps it. */
export type JakeSealedMessage = { id: string; from: string; generation: number; format: number; sealed: string };
export declare const FORMAT: number;
export declare const MAX_MESSAGE: number;
export declare const NOT_HIS: string;
export declare const OLDER_COPY: string;
export declare const TOO_LONG: string;
export declare const NEWER_KEY: string;
export declare function bytesOf(it: unknown): string;
export declare function proof(key: JakeDeviceKey, account: string): Promise<string>;
export declare function itemName(key: JakeDeviceKey, name: string): Promise<string>;
export declare function openKept(keys: JakeDeviceKey[], account: string, row: JakeItemRow): Promise<{ name: string; value: unknown }>;
export declare function sumOf(digests: Iterable<string>): Promise<string>;
export declare function openItem(keys: JakeDeviceKey[], floor: number, account: string, row: JakeItemRow, seen?: JakeItemSeen): Promise<JakeItemRead | null>;
export declare function sealMessage(key: JakeDeviceKey, account: string, id: string, from: string, content: string, salt?: Uint8Array): Promise<JakeSealedMessage>;
export declare function openMessage(keys: JakeDeviceKey[], account: string, it: JakeSealedMessage): Promise<string>;
