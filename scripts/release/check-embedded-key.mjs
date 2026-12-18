// Usage: node scripts/release/check-embedded-key.mjs <binary>
// Fails unless the built noyce binary embeds NOYCE_UPDATE_PUBLIC_KEY. Prints only found or
// missing, never the key. A path without .exe also finds the Windows binary.
import { existsSync } from 'node:fs';
import { assertEmbedsKey, updatePublicKey } from './release-runs.mjs';

try {
  const [arg] = process.argv.slice(2);
  if (!arg) throw new Error('Usage: node scripts/release/check-embedded-key.mjs <binary>');
  const file = existsSync(arg) || !existsSync(`${arg}.exe`) ? arg : `${arg}.exe`;
  assertEmbedsKey(file, updatePublicKey());
  console.log(`found: ${file} embeds the update public key`);
} catch (error) {
  console.error(`missing: ${error instanceof Error ? error.message : 'the update public key check failed'}`);
  process.exitCode = 1;
}
