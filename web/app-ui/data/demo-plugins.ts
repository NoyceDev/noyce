// Plugins in the website demo: two of the example plugins (examples/plugins), installed and on.
// The demo has no desktop, so panels (served by the desktop) are not offered and adding plugins
// says so. A test may hand the demo what a real desktop answered (window.__noyceDemoPlugins).
import type { InstalledPlugin, PluginContributions } from './plugins';

const DUSK_DARK = { canvas: '#0b0e14', panel: '#11151f', raised: '#171c28', hover: '#1c2230', selected: '#232a3b', line: '#222838', 'line-strong': '#343c52', text: '#e6e9f2', 'text-2': '#c9cfdd', muted: '#a3abbf', faint: '#9aa2b6', accent: '#7aa2f7', 'on-accent': '#0b0e14', 'brand-mark': '#7aa2f7', 'code-bg': '#171c28', code: '#f7b37a' };
const DUSK_LIGHT = { canvas: '#e9ecf3', panel: '#f7f8fb', raised: '#ffffff', hover: '#edf0f6', selected: '#e3e8f4', line: '#d8dde8', 'line-strong': '#c2c9d8', text: '#1a2033', 'text-2': '#2f3850', muted: '#4a5470', faint: '#545e7a', accent: '#3456c4', 'on-accent': '#ffffff', 'brand-mark': '#3456c4', 'code-bg': '#edf0f6', code: '#9a3d0f' };

const SEED: { plugin: InstalledPlugin; adds: PluginContributions }[] = [
  {
    plugin: { id: 'dusk-theme', name: 'Dusk', version: '1.0.0', description: 'A calm blue theme for Noyce, with a dark and a light version.', author: 'Noyce examples', enabled: true, needs_review: false, active: true, problem: null, source: { kind: 'git', label: 'https://github.com/noyce-examples/dusk-theme.git at v1.0.0' }, can_update: true, adds: ['A theme: Dusk'] },
    adds: { themes: [{ key: 'dusk-theme/dusk', plugin: 'dusk-theme', plugin_name: 'Dusk', label: 'Dusk', dark: DUSK_DARK, light: DUSK_LIGHT }], commands: [], agents: [], panels: [] },
  },
  {
    plugin: { id: 'review-kit', name: 'Review kit', version: '1.0.0', description: 'Prompts for reviewing and testing a change, plus an Aider agent preset.', author: 'Noyce examples', enabled: true, needs_review: false, active: true, problem: null, source: { kind: 'folder', label: 'Folder ~/plugins/review-kit' }, can_update: true, adds: ['3 prompts for the / menu', 'Agent Aider: runs aider --no-auto-commits'] },
    adds: {
      themes: [],
      commands: [
        { plugin: 'review-kit', name: 'review-diff', description: 'Review the current changes for bugs and missing tests', prompt: 'Review the changes in this branch. List real bugs first, with file and line, then missing tests. Skip style nits.' },
        { plugin: 'review-kit', name: 'write-tests', description: 'Add tests for the code you just changed', prompt: 'Write tests for the code you changed in this chat. Cover the main path and the edge cases, run them, and tell me what failed.' },
        { plugin: 'review-kit', name: 'explain-change', description: 'Explain the change in plain words for a reviewer', prompt: 'Explain what this change does and why, in plain words a reviewer can read in two minutes. Mention anything risky.' },
      ],
      agents: [{ plugin: 'review-kit', id: 'aider', label: 'Aider', agent: 'generic-cli:plugin:review-kit:aider', command_line: 'aider --no-auto-commits', installed: true }],
      panels: [],
    },
  },
];

type Injected = { plugins: InstalledPlugin[]; contributions: PluginContributions };

export class DemoPlugins {
  private items = SEED.map((s) => ({ plugin: { ...s.plugin }, adds: s.adds }));
  private injected: Injected | null = (typeof window !== 'undefined' && (window as { __noyceDemoPlugins?: Injected }).__noyceDemoPlugins) || null;

  contributions(): PluginContributions {
    if (this.injected) return this.injected.contributions;
    const on = this.items.filter((i) => i.plugin.enabled);
    return {
      themes: on.flatMap((i) => i.adds.themes),
      commands: on.flatMap((i) => i.adds.commands),
      agents: on.flatMap((i) => i.adds.agents),
      panels: on.flatMap((i) => i.adds.panels),
    };
  }

  private list(): InstalledPlugin[] {
    return this.injected ? this.injected.plugins : this.items.map((i) => i.plugin);
  }

  /** The reply body for a plugin command, or null when it is not one. Throws for what the demo cannot do. */
  command(request: Record<string, unknown>, note: string): Record<string, unknown> | null {
    switch (request.type) {
      case 'plugin_list': return { plugins: this.list() };
      case 'plugin_contributions': return { ...this.contributions() };
      case 'plugin_enable': {
        const item = this.items.find((i) => i.plugin.id === request.id);
        if (!item || this.injected) throw new Error(note);
        item.plugin = { ...item.plugin, enabled: request.enabled === true, active: request.enabled === true };
        return { review: null, plugins: this.list() };
      }
      case 'plugin_remove': {
        if (this.injected) throw new Error(note);
        this.items = this.items.filter((i) => i.plugin.id !== request.id);
        return { plugins: this.list() };
      }
      case 'plugin_cancel': return {};
      case 'plugin_stage': case 'plugin_update': case 'plugin_install': throw new Error(note);
      default: return null;
    }
  }
}
