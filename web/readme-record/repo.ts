import { execFileSync } from 'node:child_process';
import { mkdir, rm, writeFile } from 'node:fs/promises';
import path from 'node:path';

// A throwaway Git repo ("storefront") with a few commits and uncommitted edits, plus one invented
// Claude Code session that points at it, so the real daemon shows real Git, files and terminals.
export const SCRATCH = process.env.NOYCE_README_SCRATCH || path.resolve(__dirname, 'out', 'scratch');
export const REPO = path.join(SCRATCH, 'repos', 'storefront');

const git = (...args: string[]) => execFileSync('git', ['-c', 'user.name=Demo Dev', '-c', 'user.email=demo@example.com', '-C', REPO, ...args], { stdio: 'pipe' });

const CHECKOUT = [
  "import { useState } from 'react';", "import type { Address } from './types';", '',
  'export function CheckoutForm({ cart }: Props) {', '  const [address, setAddress] = useState<Address | null>(null);', '  const [note, setNote] = useState("");',
  '  const total = cart.items.reduce((sum, item) => sum + item.price * item.qty, 0);', '',
  '  return <AddressForm onSubmit={setAddress} />;', '}', '',
].join('\n');

export async function seedRepo(home: string) {
  await rm(REPO, { recursive: true, force: true });
  await mkdir(path.join(REPO, 'src', 'checkout'), { recursive: true });
  git('init', '-q', '-b', 'main');
  git('config', 'user.name', 'Demo Dev');
  git('config', 'user.email', 'demo@example.com');
  await writeFile(path.join(REPO, 'README.md'), '# storefront\n\nA small demo shop.\n');
  await writeFile(path.join(REPO, 'src', 'checkout', 'CheckoutForm.tsx'), CHECKOUT);
  await writeFile(path.join(REPO, 'src', 'checkout', 'types.ts'), 'export type Address = { street: string; city: string };\n');
  await writeFile(path.join(REPO, 'src', 'cart.ts'), 'export const emptyCart = { items: [] };\n');
  git('add', '-A'); git('commit', '-q', '-m', 'Add checkout form');
  await writeFile(path.join(REPO, 'src', 'cart.ts'), 'export const emptyCart = { items: [] as CartItem[] };\n');
  git('commit', '-qam', 'Type the empty cart');
  await writeFile(path.join(REPO, 'README.md'), '# storefront\n\nA small demo shop with a cart and a checkout form.\n');
  git('commit', '-qam', 'Describe the shop in the README');
  // Uncommitted work: two separate hunks in one file, and a new file.
  const edited = CHECKOUT
    .replace('  const [note, setNote] = useState("");', '  const [note, setNote] = useState("");\n  const saved = useSavedAddresses();')
    .replace('  return <AddressForm onSubmit={setAddress} />;', '  if (saved.length && !address) {\n    return <AddressPicker addresses={saved} onPick={setAddress} />;\n  }\n  return <AddressForm onSubmit={setAddress} />;');
  await writeFile(path.join(REPO, 'src', 'checkout', 'CheckoutForm.tsx'), edited);
  await writeFile(path.join(REPO, 'src', 'checkout', 'useSavedAddresses.ts'), 'export function useSavedAddresses() {\n  return [] as Address[];\n}\n');
  // One invented Claude Code session in that repo.
  const id = 'e0000000-0000-4000-8000-0000000000e1';
  const now = Date.now();
  const line = (type: string, text: string, uuid: string, parent: string | null, ms: number) => JSON.stringify(type === 'user'
    ? { parentUuid: parent, isSidechain: false, type, message: { role: 'user', content: [{ type: 'text', text }] }, uuid, timestamp: new Date(ms).toISOString(), entrypoint: 'cli', cwd: REPO, sessionId: id, version: '2.1.325', gitBranch: 'main' }
    : { parentUuid: parent, isSidechain: false, type, message: { model: 'claude-opus-5', id: `msg-${uuid}`, type: 'message', role: 'assistant', content: [{ type: 'text', text }], stop_reason: 'end_turn', usage: { input_tokens: 1200, cache_creation_input_tokens: 9000, cache_read_input_tokens: 42000, output_tokens: 900 } }, requestId: `req-${uuid}`, uuid, timestamp: new Date(ms).toISOString(), entrypoint: 'cli', cwd: REPO, sessionId: id, version: '2.1.325', gitBranch: 'main' });
  const dir = path.join(home, 'claude', 'projects', '-scratch-storefront');
  await mkdir(dir, { recursive: true });
  await writeFile(path.join(dir, `${id}.jsonl`), [
    line('user', 'Offer saved addresses before the checkout form.', 'u0', null, now - 600_000),
    line('assistant', 'Added a saved addresses picker to the checkout form and a hook that reads them. The new address form still opens when there are none.', 'a0', 'u0', now - 540_000),
  ].join('\n') + '\n');
}
