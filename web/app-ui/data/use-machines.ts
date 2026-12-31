// The machine list as a React hook, shared by the chat list and a chat's Overview.
import { useCallback, useEffect, useState } from 'react';
import type { Source } from './source';
import { useDataChanged } from './changes';
import { useKept } from './kept';
import { loadMachines, type MachineInventory } from './machines';

/**
 * Loads the machines once, again when a target is saved or removed anywhere, and every
 * `pollMs` while given (connection states of remote chats change without an event).
 */
export function useMachines(source: Source, { enabled = true, pollMs }: { enabled?: boolean; pollMs?: number } = {}): { inventory: MachineInventory | null; error: string; reload: () => void } {
  const [inventory, setInventory] = useKept<MachineInventory | null>(source, 'machines', null);
  const [error, setError] = useState('');
  const reload = useCallback(() => {
    if (!enabled) return;
    loadMachines(source)
      .then((r) => { setInventory({ machines: r.machines, sessions: r.sessions, tunnels: r.tunnels }); setError(''); })
      .catch((e: Error) => setError(e?.message || 'no answer'));
  }, [source, enabled, setInventory]);
  useEffect(() => { reload(); }, [reload]);
  useEffect(() => {
    if (!enabled || !pollMs) return undefined;
    const timer = window.setInterval(reload, pollMs);
    return () => window.clearInterval(timer);
  }, [reload, enabled, pollMs]);
  useDataChanged(enabled ? source : null, ['ssh'], () => reload());
  return { inventory, error, reload };
}
