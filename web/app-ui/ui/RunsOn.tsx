// The "Runs on" picker of Tasks and scheduled tasks: this computer or a saved SSH machine. A WSL
// distro is chosen by its project folder, as for any chat started from a folder.
import { useEffect, useState } from 'react';
import type { Source } from '../data/source';
import { loadMachines, type Machine } from '../data/machines';
import { Select, SelectOption } from './Select';

/** The saved SSH machines, read once per source. */
export function useSshMachines(source: Pick<Source, 'command'>): Machine[] {
  const [machines, setMachines] = useState<Machine[]>([]);
  useEffect(() => {
    let live = true;
    loadMachines(source).then(({ machines: all }) => { if (live) setMachines(all.filter((m) => m.kind === 'ssh')); }).catch(() => {});
    return () => { live = false; };
  }, [source]);
  return machines;
}

/** '' is this computer; a machine that cannot take an agent now is listed but cannot be picked. */
export function RunsOnSelect({ machines, value, onChange, id }: { machines: Machine[]; value: string; onChange: (id: string) => void; id?: string }) {
  return (
    <Select id={id} aria-label="Runs on" value={value} onValueChange={onChange}>
      <SelectOption value="">This computer</SelectOption>
      {machines.map((m) => <SelectOption key={m.id} value={m.id} disabled={Boolean(m.blocked)}>{m.name}</SelectOption>)}
    </Select>
  );
}
