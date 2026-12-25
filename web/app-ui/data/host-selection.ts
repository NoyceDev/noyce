export interface PairedHost {
  id: string;
  name: string;
  lastSeenAt: string;
  online: boolean;
  remoteEnabled: boolean;
  /** False while the computer's own Remote switch is off; null when the computer does not say. */
  accepting?: boolean | null;
  /** The person reported it lost. A phone goes there only when the person picks it. */
  lost?: boolean;
}

/** Whether a computer says its own Remote switch is off, so phones cannot connect for now. */
export function hostPaused(host: Pick<PairedHost, 'accepting'> | null | undefined): boolean {
  return host?.accepting === false;
}

export interface HostCapabilities {
  platform: string;
  arch: string;
  features: Record<string, boolean>;
}

/**
 * Picks the selected host if Remote is on there, otherwise the first host with Remote on. A remembered
 * host that is away gives way to one that is online, so a closed laptop never blocks a running
 * desktop; a host the person switched to or was connected to (`keepSelected`) is kept while it is away
 * or its Remote is off.
 */
export function pickActiveHost(hosts: PairedHost[], selectedId?: string | null, keepSelected = false): PairedHost | null {
  const kept = keepSelected && hosts.find((h) => h.id === selectedId);
  if (kept) return kept;
  const enabled = hosts.filter((h) => h.remoteEnabled && !h.lost);
  const selected = selectedId ? enabled.find((h) => h.id === selectedId) : undefined;
  if (selected?.online) return selected;
  return enabled.find((h) => h.online) ?? selected ?? enabled[0] ?? null;
}

/** Another computer to use while the selected one does not answer. */
export interface SwitchOffer {
  id: string;
  name: string;
  /** False when that computer still has to accept this device. */
  approved: boolean;
  /** Remote was turned off on the selected computer, so it does not answer for a known reason. */
  off: boolean;
}

/** The computers that could take over from `selectedId`: online with Remote on, the last seen first. */
export function otherHostsOnline(hosts: PairedHost[], selectedId: string): PairedHost[] {
  return hosts.filter((h) => h.id !== selectedId && h.online && h.remoteEnabled && !h.lost && !hostPaused(h));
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

export interface HostSwitchRow { id: string; name: string; status: string; current: boolean; disabled: boolean }

/**
 * The rows of the phone sheet's computer switcher: one per paired desktop, the active one marked.
 * Empty with a single desktop, where the sheet shows that computer alone and nothing to switch to.
 */
export function hostSwitchRows(hosts: PairedHost[], activeId: string, link: string): HostSwitchRow[] {
  if (hosts.length < 2) return [];
  return hosts.map((h) => {
    const current = h.id === activeId;
    const status = !h.remoteEnabled || hostPaused(h) ? 'Remote is off'
      : current ? (link === 'ready' ? 'Connected' : 'Connecting')
      : h.lost ? 'Reported lost' : h.online ? 'Online' : 'Offline';
    return { id: h.id, name: h.name, status, current, disabled: !h.remoteEnabled };
  });
}
