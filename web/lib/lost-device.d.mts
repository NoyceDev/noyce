/** A device that asks a computer to let it in, after the lost-device step number `step`. */
export type LostAsking = { account: string; step: number; computer: string; request: string; publicKey: string };
export declare function deviceCode(publicKey: string): Promise<string>;
export declare function vouch(key: { generation: number; secret: string }, asking: LostAsking): Promise<{ generation: number; proof: string }>;
