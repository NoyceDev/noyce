// The devices a person can have lost, as one list: the computers of Remote and the devices that
// read Jake. A computer stands in both and nothing but its name says so.
export type JakeNamed = { id: string; name: string; kind: string };
export type Lost = { key: string; name: string; kind: string; desktop?: string; jake?: string; seen?: string | null };
type Computer = { id: string; name: string; last_seen_at?: string | null };

/** One line for each device. A computer and a device of Jake's become one only when no other has their name. */
export function lostList(computers: Computer[], jakes: JakeNamed[]): Lost[] {
  const alone = (name: string) => computers.filter((it) => it.name === name).length === 1
    && jakes.filter((it) => it.kind === 'computer' && it.name === name).length === 1;
  const paired = computers.map((it): Lost => ({
    key: it.id, name: it.name, kind: 'computer', desktop: it.id, seen: it.last_seen_at,
    jake: alone(it.name) ? jakes.find((one) => one.kind === 'computer' && one.name === it.name)!.id : undefined,
  }));
  const rest = jakes.filter((it) => !paired.some((one) => one.jake === it.id));
  return [...paired, ...rest.map((it): Lost => ({ key: it.id, name: it.name, kind: it.kind, jake: it.id }))];
}

/**
 * What the list alone cannot say about the picked device: which of Jake's devices a computer is,
 * or which computer in Remote one of Jake's is. Empty when nothing has to be asked.
 */
export function unclear(list: Lost[], it: Lost): Lost[] {
  if (it.kind !== 'computer' || (it.desktop && it.jake)) return [];
  return list.filter((one) => one.kind === 'computer' && (it.desktop ? !one.desktop : !one.jake));
}
