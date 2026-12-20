// Display metadata shared by machine and automation pickers. Launch rules live in Rust.
export const REMOTE_AGENTS = [
  { agent: 'claude-code', cli: 'claude', name: 'Claude Code', resume: true },
  { agent: 'codex', cli: 'codex', name: 'Codex', resume: true },
  { agent: 'antigravity', cli: 'agy', name: 'Antigravity', resume: false },
  { agent: 'opencode', cli: 'opencode', name: 'OpenCode', resume: false },
  { agent: 'generic-cli:aider', cli: 'aider', name: 'Aider', resume: false },
  { agent: 'generic-cli:goose', cli: 'goose', name: 'Goose', resume: false },
  { agent: 'generic-cli:cline', cli: 'cline', name: 'Cline', resume: false },
  { agent: 'generic-cli:gemini', cli: 'gemini', name: 'Gemini CLI', resume: false },
];
