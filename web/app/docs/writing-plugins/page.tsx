import DocPage from "../../../components/DocPage";
import { pageMetadata } from "../../../lib/seo";

export const metadata = pageMetadata(
  "/docs/writing-plugins",
  "Writing a Noyce Plugin: Manifest and Panel API",
  "The noyce-plugin.json reference: fields, themes, prompts, agent presets, panels, permissions and the postMessage API panels use."
);

const MANIFEST = `{
  "id": "my-plugin",
  "name": "My plugin",
  "version": "1.0.0",
  "description": "What it adds, in one sentence.",
  "author": "Your name",
  "noyceVersion": ">=2.0.0",
  "permissions": ["chat.read", "chat.changes.read"],
  "contributes": {
    "themes": [{ "id": "night", "label": "Night", "dark": { "canvas": "#0b0e14", "panel": "#11151f", "text": "#e6e9f2", "accent": "#7aa2f7" } }],
    "commands": [{ "name": "review-diff", "description": "Review the changes", "prompt": "Review the changes in this branch." }],
    "agents": [{ "id": "aider", "label": "Aider", "command": "aider", "args": ["--no-auto-commits"], "env": ["OPENAI_API_KEY"], "resumeArgs": ["--restore-chat-history"] }],
    "panels": [{ "id": "stats", "title": "Diff stats", "entry": "panel/index.html" }]
  }
}`;

const PANEL = `const pending = new Map();
let nextId = 1;
function call(method) {
  return new Promise((resolve, reject) => {
    const id = nextId++;
    pending.set(id, { resolve, reject });
    window.parent.postMessage({ noyce: 1, id, method }, '*');
  });
}
window.addEventListener('message', (event) => {
  if (event.source !== window.parent || event.data?.noyce !== 1) return;
  if (event.data.event === 'refresh') return render();
  const waiting = pending.get(event.data.id);
  if (!waiting) return;
  pending.delete(event.data.id);
  event.data.ok ? waiting.resolve(event.data.result) : waiting.reject(new Error(event.data.error));
});
async function render() {
  const { files, added, removed } = await call('chat.changes');
  document.body.textContent = files.length + ' files, +' + added + ' -' + removed;
}
render();`;

export default function Page() {
  return (
    <DocPage
      path="/docs/writing-plugins"
      published="2026-12-05"
      title="Writing a Noyce Plugin: Manifest and Panel API"
      answer="A plugin is a folder with noyce-plugin.json at its top. The manifest names the plugin, the Noyce versions it works with and what it contributes: themes, commands (prompts), agents (terminal agent presets), MCP servers to import and panels. Panels are HTML files in the folder that talk to Noyce with postMessage, limited to the permissions the manifest lists."
    >
      <section>
        <h2>{"The manifest"}</h2>
        <pre tabIndex={0}><code>{MANIFEST}</code></pre>
        <ul>
          <li>{"id: 2 to 48 lowercase letters, digits and single hyphens. It names the plugin's folder, so it must be unique."}</li>
          <li>{"name (up to 60 characters), version (MAJOR.MINOR.PATCH), description (up to 200), author (up to 80)."}</li>
          <li>{"noyceVersion: the Noyce versions it works with, as comparators joined by spaces: >=2.0.0, <3.0.0, ^2.0.0, ~2.1.0 or *."}</li>
          <li>{"permissions: only for panels; see the panel API below."}</li>
          <li>{"contributes: at least one of themes (up to 8), commands (up to 50), agents (up to 4), mcpServers (up to 8) and panels (up to 4). Unknown fields are refused, so typos show up at once."}</li>
        </ul>
        <p>{"Files and folders whose names start with a dot are not installed. A plugin is at most 200 files and 2 MB, each file at most 1 MB, and it may not contain links."}</p>
      </section>
      <section>
        <h2>{"Themes"}</h2>
        <p>{"Each theme has an id, a label and a dark palette, a light palette or both. A palette sets Noyce's colour tokens as #rrggbb values: canvas, panel, raised, hover, selected, line, line-strong, text, text-2, muted, faint, accent, on-accent, attention, on-attention, brand-mark, ok, warn, warn-bg, warn-line, warn-text, danger, code-bg and code. canvas, panel, text and accent are required. Text colours must read at 4.5:1 or better on panel (and text on canvas), on-accent at 4.5:1 on accent, and accent at 3:1 on panel; a palette that does not is refused with the ratio it reached."}</p>
      </section>
      <section>
        <h2>{"Commands"}</h2>
        <p>{"Each command has a name (lowercase letters, digits and hyphens; Noyce adds the /), a description of up to 140 characters and a prompt of up to 8000 characters. They show under Commands in the / menu for every agent, and picking one puts the prompt in the message box."}</p>
      </section>
      <section>
        <h2>{"Agents"}</h2>
        <p>{"Each agent preset has an id, a label, a command (a program name on PATH such as aider, never a path, a shell or sudo), args, env (names of environment variables it reads, shown to the person; their values stay in the environment) and optional resumeArgs for a resume command. Arguments that turn off an agent's permission prompts, such as --yolo or --dangerously-skip-permissions, are refused. The person sees the exact command line before turning the plugin on, and a changed command needs approval again. The agent runs in a terminal pane, so Noyce does not report its tokens or cost."}</p>
      </section>
      <section>
        <h2>{"MCP servers"}</h2>
        <p>{"Each entry in mcpServers has an id, a command (a program name on PATH such as npx, with the same rules as agents), args and env (names of the values it needs). Noyce never starts them on its own: while the plugin is on, they are offered under Servers your agents already have in Settings > MCP servers, with the exact command, and the person imports the ones they want and enters the values there."}</p>
      </section>
      <section>
        <h2>{"Panels"}</h2>
        <p>{"Each panel has an id, a title and entry, the path of an HTML file in the plugin with / between folders. Noyce serves the folder from the desktop to a sandboxed frame (scripts only, with no access to Noyce's pages) under this content policy: scripts, styles, images and fonts only from the plugin folder, inline styles allowed, inline scripts, network requests, forms and frames blocked. Put your script in its own .js file. A panel that navigates to another page is disconnected."}</p>
        <h3>{"Panel API"}</h3>
        <p>{"Send a call to the parent window as { noyce: 1, id, method }, with id a whole number you choose. Noyce answers { noyce: 1, id, ok: true, result } or { noyce: 1, id, ok: false, error }. When the chat's changes may have moved, Noyce sends { noyce: 1, event: 'refresh' }. Calls are limited to 20 a second and 2 KB each."}</p>
        <ul>
          <li>{"chat.get (permission chat.read): { title, agent, project, state } of the open chat."}</li>
          <li>{"chat.changes (permission chat.changes.read): { files: [{ file, added, removed }], added, removed }. Line counts only, never the diff text."}</li>
          <li>{"theme.get (permission theme.read): { mode, colors } with the current values of the colour tokens."}</li>
        </ul>
        <p>{"A call the manifest does not have permission for is answered with ok: false and an error naming the permission to add. There are no calls that change Noyce, send messages or read files or secrets."}</p>
        <pre tabIndex={0}><code>{PANEL}</code></pre>
      </section>
      <section>
        <h2>{"Testing and publishing"}</h2>
        <p>{"Add your folder in Settings > Plugins > Add a plugin > Folder; the review lists any problem with the field and the fix. To update after editing, select Update on the plugin. To share it, push the folder to a git repository and tag releases like v1.0.0: Noyce installs the newest version tag, and Update moves to a newer one."}</p>
      </section>
      <section>
        <h2>Related reading</h2>
        <p><a href="/docs/plugins">Plugins</a> · <a href="/docs/quick-actions">Quick actions</a> · <a href="/docs/settings-reference">Settings reference</a></p>
      </section>
    </DocPage>
  );
}
