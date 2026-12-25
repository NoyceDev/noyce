// Plain words for Settings > Diagnostics checks and Settings > Agents setup steps. Pure, so the
// wording can be tested without a desktop connection.

export type CheckTone = 'ok' | 'warn' | 'fail';

/** How a doctor check's status reads: a word a person understands, an icon and a colour. */
export function checkStatus(status: string): { tone: CheckTone; label: string; icon: 'check' | 'info' | 'close' } {
  if (status === 'ok' || status === 'pass') return { tone: 'ok', label: 'OK', icon: 'check' };
  if (status === 'fail' || status === 'error') return { tone: 'fail', label: 'Problem', icon: 'close' };
  return { tone: 'warn', label: 'Needs attention', icon: 'info' };
}

/** Problems first, then things needing attention, then passing checks; ties keep their order. */
export function checkRank(status: string): number {
  const tone = checkStatus(status).tone;
  return tone === 'fail' ? 0 : tone === 'warn' ? 1 : 2;
}

/** Splits text on `backticks` so commands inside a fix line can be shown as code. */
export function codeSegments(text: string): { code: boolean; text: string }[] {
  const parts = text.split('`');
  // An unpaired backtick is not code: keep the text as written.
  if (parts.length % 2 === 0) return [{ code: false, text }];
  return parts.map((part, i) => ({ code: i % 2 === 1, text: part })).filter((part) => part.text !== '');
}

/** `missing`: the daemon's checklist words when a step needs doing again (Noyce moved). */
export type SetupStep = { id: string; label: string; note?: string; state: string; optional: boolean; command?: string | null; /** Brings an installed agent up to date. */ update?: string | null; missing?: string | null };

/** What a setup row offers: a daemon button, a command to copy, a download page, or only its state. */
export type StepAction =
  | { kind: 'limits' }
  | { kind: 'command'; command: string; what: string }
  | { kind: 'link'; href: string; what: string }
  | { kind: 'none' };

/** The words a step's state shows as, and whether it needs the person. */
export function stepState(step: SetupStep): { label: string; tone: '' | 'ok' | 'warn' } {
  if (step.state === 'done') return { label: 'Done', tone: 'ok' };
  if (step.state === 'waiting') return { label: 'Waiting', tone: '' };
  if (step.state === 'unknown') return { label: 'Not checked', tone: '' };
  return step.optional ? { label: 'Optional', tone: '' } : { label: 'Needed', tone: 'warn' };
}

/**
 * The action for one setup step. Only Exact limits can be turned on through the desktop; every
 * other step names a command the person runs in their own terminal, so it is shown with a line on
 * what it does. Commands come as `claude  (then type /login)`: the part in brackets is an
 * instruction, not part of what is copied.
 */
export function stepAction(step: SetupStep, agentName: string): StepAction {
  if (step.state === 'done') return { kind: 'none' };
  if (step.id === 'limits' && step.state === 'todo') return { kind: 'limits' };
  const raw = (step.command || '').trim();
  if (!raw) return { kind: 'none' };
  const download = /^Download .* from (https:\/\/\S+)$/.exec(raw);
  if (download) return { kind: 'link', href: download[1], what: `Install ${agentName} from its download page, then select Check again.` };
  const hinted = /^(.*?)\s+\((then .*)\)$/.exec(raw);
  const command = hinted ? hinted[1].trim() : raw;
  const then = hinted ? `, ${hinted[2]}` : '';
  const what: Record<string, string> = {
    installed: `Installs ${agentName}. Select ${step.missing ? 'Reinstall' : 'Install'} to run it from here, or run it in a terminal, then select Check again.`,
    signed_in: `Opens ${agentName} to sign in. Run it in a terminal${then}.`,
    integrated: 'Run it in a terminal, then select Check again.',
    protocol_approvals: `Run it in a terminal. ${agentName} chats you start after that use it.`,
    limits: `Reads ${agentName} plan limits with your existing sign-in. Run it in a terminal.`,
    first_data: `Starts ${agentName}${then}. Run it in a terminal, or start a chat in Noyce.`,
  };
  return { kind: 'command', command, what: what[step.id] || `Run it in a terminal${then}, then select Check again.` };
}

/** A `providers/overview` row, as much of it as the Limits row reads. */
export type LimitsOverviewRow = { provider: string; source_label?: string; enable_hint?: string | null; enable_command?: string | null; windows?: unknown[] };

/**
 * Where one agent's limits come from, in plain words, for the Limits row on its Settings card.
 * Reads the same `limits` and `providers/overview` answers as Insights.
 */
export function limitsRow(agent: string, agentName: string, overview: LimitsOverviewRow[], exact: { id: string; enabled: boolean }[]): { text: string; on: boolean } {
  const row = overview.find((r) => r.provider === (agent === 'claude' ? 'claude-code' : agent));
  const on = Boolean(exact.find((s) => s.id === agent)?.enabled);
  const waiting = !row?.windows?.length && row?.enable_hint ? ` ${row.enable_hint}` : '';
  const text = !row
    ? `${agentName} does not report plan limits.`
    : on
      ? `Exact limits, read every minute with your ${agentName} sign-in.${waiting}`
      : row.enable_command
        ? `${row.enable_hint || `Limits are off for ${agentName}.`} Turn on exact limits to see them.`
        : row.source_label === 'Status line'
          ? `From the ${agentName} status line.${waiting}`
          : `From ${agentName}'s own logs, after each request.${waiting}`;
  return { text, on };
}

/** An exact-limits source as the desktop lists it (`GET limits`). */
export type LimitsSource = { id: string; name: string; enabled: boolean; last_refreshed: string | null; issue: string | null; fallback: string; places?: LimitsPlace[] };

/** The status word beside an agent's exact-limits switch. */
export function limitsStatus(source: LimitsSource, ago: (iso: string) => string = (iso) => iso): { text: string; tone: string } {
  if (!source.enabled) return { text: 'Off', tone: '' };
  if (source.issue) return { text: 'Needs attention', tone: 'warn' };
  // Every place read idle: nothing to fix, it is just not signed in anywhere it was used.
  if (source.places?.length && source.places.every((p) => p.state === 'idle')) return { text: 'Not signed in', tone: '' };
  if (source.last_refreshed) return { text: `Refreshed ${ago(source.last_refreshed)}`, tone: 'ok' };
  return { text: 'Waiting for the first reading', tone: '' };
}

/** One place's exact-limits state from the desktop: this computer or a WSL distro. */
export type LimitsPlace = { place: string; state: 'ok' | 'idle' | 'needs_attention'; text: string };

/**
 * A line per place, so a place nobody uses ("Not signed in on this computer") reads as neutral
 * beside one that works, and only a place in use with a problem is named as one.
 */
export function placeLines(places: LimitsPlace[] | undefined): { text: string; tone: string }[] {
  const cap = (place: string) => place.charAt(0).toUpperCase() + place.slice(1);
  return (places || []).map((p) => p.state === 'ok'
    ? { text: `${cap(p.place)}: limits read`, tone: 'ok' }
    : p.state === 'idle'
      ? { text: p.text, tone: '' }
      : { text: `${cap(p.place)}: ${p.text}`, tone: 'warn' });
}
