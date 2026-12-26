import type { JakeDeviceKey, JakeDeviceNumbers } from './jake-device.mjs';

export declare function sealWith(side: 'ask' | 'reply', key: JakeDeviceKey, account: string, numbers: JakeDeviceNumbers, text: string, salt?: Uint8Array): Promise<string>;
export declare function openWith(side: 'ask' | 'reply', key: JakeDeviceKey, account: string, numbers: JakeDeviceNumbers, sealed: unknown): Promise<string>;
export declare function keyTag(key: JakeDeviceKey, account: string): Promise<string>;
export declare function numberOf(prefix: string, counted: number): string;
export declare function sealRequest(key: JakeDeviceKey, account: string, numbers: JakeDeviceNumbers, request: Record<string, unknown>, salt?: Uint8Array): Promise<Record<string, unknown> & { type: 'jake'; op: 'sealed' }>;
export declare function openAnswer(key: JakeDeviceKey, account: string, numbers: JakeDeviceNumbers, reply: unknown): Promise<Record<string, unknown>>;
