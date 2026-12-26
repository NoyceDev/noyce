/** A device that asks a computer to let it in, after the lost-device step number `step`. */
export type LostAsking = { account: string; step: number; computer: string; request: string; publicKey: string };
export declare function deviceCode(publicKey: string): Promise<string>;
/** One of Jake's devices as it says yes: its key pair, its id among his, and his devices. */
export type LostVoucher = { local: { privateKey: CryptoKey | Uint8Array; publicHex: string }; me: string; members: { id: string; key: string; kind: string }[] };
export declare function vouch(voucher: LostVoucher, asking: LostAsking): Promise<{ by: string; marks: Record<string, string> }>;
