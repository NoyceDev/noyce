// Spending limits: the pure rules behind the Insights form and the chat notice.

export type Rule = { id: string; agent?: string | null; max_spend_usd?: number | null; max_turns?: number | null; action: string };

export const WARN_ID = 'spend-warn';
export const STOP_ID = 'spend-stop';
const AGENT_NAMES: Record<string, string> = { 'claude-code': 'Claude Code', codex: 'Codex', antigravity: 'Antigravity', opencode: 'OpenCode' };

/** One saved rule in plain words. */
export function ruleText(rule: Rule): string {
  const who = rule.agent ? `a ${AGENT_NAMES[rule.agent] ?? rule.agent} chat` : 'a chat';
  const what = rule.max_spend_usd != null ? `costs more than $${rule.max_spend_usd}` : `has more than ${rule.max_turns ?? 0} turns`;
  return `${rule.action === 'HardStop' ? 'Stop' : 'Warn'} when ${who} ${what}`;
}

/** The amount typed in a box: null when empty (limit off), NaN when not usable. */
export function parseAmount(text: string): number | null {
  const value = text.trim().replace(/^\$/, '');
  if (!value) return null;
  const n = Number(value);
  return Number.isFinite(n) && n > 0 && n <= 100000 ? n : Number.NaN;
}

/** Plain errors for the two boxes, or an empty object when they can be saved. */
export function spendingErrors(warn: string, stop: string): { warn?: string; stop?: string } {
  const errors: { warn?: string; stop?: string } = {};
  const w = parseAmount(warn);
  const s = parseAmount(stop);
  if (Number.isNaN(w)) errors.warn = 'Enter an amount above $0, for example 10.';
  if (Number.isNaN(s)) errors.stop = 'Enter an amount above $0, for example 25.';
  if (!errors.warn && !errors.stop && w !== null && s !== null && s < w) errors.stop = 'Set the stop amount at or above the warning amount.';
  return errors;
}

export type SpendHit = { chat: string; rule_id: string; stop: boolean; limit: number; cost: number; resumed?: boolean; outside?: boolean };

/** The hit to show for a chat: a stop that holds it first, otherwise a warning. */
export function shownHit(hits: SpendHit[]): SpendHit | null {
  return hits.find((hit) => hit.stop && !hit.resumed && !hit.outside)
    ?? hits.find((hit) => !hit.stop || (hit.outside && !hit.resumed)) ?? null;
}
