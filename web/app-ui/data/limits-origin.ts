// Which limits reading belongs to where a chat runs. One shared rule for the new-chat composer and the
// open-chat header, so the number next to an agent always matches the environment it runs in.
import type { ProviderLimits } from './source';

/** The origin of a WSL distribution, as the daemon names it. "" is this computer. */
export function originOfDistro(distro: string | null | undefined): string {
  return distro ? `wsl:${distro}` : '';
}

/** The origin a folder lives in: a `\\wsl.localhost\<distro>\...` path belongs to that distro, anything else to this computer. */
export function originOfWorkspace(path: string | null | undefined): string {
  const m = /^[\\/]{2}wsl(?:\.localhost|\$)[\\/]([^\\/]+)/i.exec(path || '');
  return m ? originOfDistro(m[1]) : '';
}

/** Where a chat's limits come from: an SSH chat's `ssh://address/folder` is that machine's (`ssh:address`), else as {@link originOfWorkspace}. */
export function limitsOriginOfWorkspace(path: string | null | undefined): string {
  const address = /^ssh:\/\/([^/]+)/.exec(path || '')?.[1];
  return address ? `ssh:${address}` : originOfWorkspace(path);
}

/** A person-readable name for an origin when the caller has no better label. */
export function originName(origin: string): string {
  if (!origin) return 'this computer';
  const i = origin.indexOf(':');
  return i > 0 ? `${origin.slice(0, i).toUpperCase()}: ${origin.slice(i + 1)}` : origin;
}

/**
 * The provider's limits card for an origin, or null when that environment has not reported any.
 * A card with origins covers exactly those; a card without origins is a reading from this computer.
 * It never falls back to another environment's number.
 */
export function limitsForOrigin(limits: ProviderLimits[] | null | undefined, provider: string, origin: string): ProviderLimits | null {
  const own = (limits || []).filter((p) => p.provider === provider);
  return own.find((p) => (p.origins?.length ? p.origins.includes(origin) : origin === '')) || null;
}

/** Plain words for an environment with no reading, naming the agent and the environment. */
export function noLimitsText(agentName: string, environment: string): string {
  return `No ${agentName} limits reported from ${environment} yet`;
}
