export interface PairedHost {
  id: string;
  name: string;
  lastSeenAt: string;
  online: boolean;
  remoteEnabled: boolean;
}

export interface HostCapabilities {
  platform: string;
  arch: string;
  features: Record<string, boolean>;
}

/** Picks the explicitly selected host if remote-enabled, otherwise the first remote-enabled host. */
export function pickActiveHost(hosts: PairedHost[], selectedId?: string | null): PairedHost | null {
  const enabled = hosts.filter((h) => h.remoteEnabled);
  if (selectedId) {
    const match = enabled.find((h) => h.id === selectedId);
    if (match) return match;
  }
  return enabled[0] ?? null;
}

/** Parses a `host_capabilities` daemon reply into typed platform + feature flags. */
export function parseHostCapabilities(reply: Record<string, unknown> | null | undefined): HostCapabilities | null {
  if (!reply || reply.type !== 'host_capabilities' || typeof reply.platform !== 'string') return null;
  const rawFeatures = reply.features && typeof reply.features === 'object' ? (reply.features as Record<string, unknown>) : {};
  const features: Record<string, boolean> = {};
  for (const [key, value] of Object.entries(rawFeatures)) {
    if (typeof value === 'boolean') features[key] = value;
  }
  return {
    platform: reply.platform,
    arch: typeof reply.arch === 'string' ? reply.arch : '',
    features,
  };
}
