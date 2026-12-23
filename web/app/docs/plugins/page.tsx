import DocPage from "../../../components/DocPage";
import { pageMetadata, buildHowToJsonLd } from "../../../lib/seo";

export const metadata = pageMetadata(
  "/docs/plugins",
  "Plugins: Themes, Prompts, Agents and Panels | Noyce",
  "Add plugins to Noyce from a folder, a zip file or a git address. Review what each adds and may access before you turn it on."
);

const howto = buildHowToJsonLd("Add a plugin", "Add a Noyce plugin and turn it on after reviewing it.", [
  { name: "Open Settings", text: "Open Settings and choose Plugins, then select Add a plugin." },
  { name: "Choose where it comes from", text: "Pick Folder, Zip file or Git address and choose the plugin." },
  { name: "Review it", text: "Read what the plugin adds, the exact commands its agents run and what its panels may see." },
  { name: "Turn it on", text: "Select Add and turn on, or Add, keep off to turn it on later." },
]);

export default function Page() {
  return (
    <DocPage
      path="/docs/plugins"
      updated="2026-12-18"
      published="2026-12-05"
      title="Plugins: Themes, Prompts, Agents and Panels"
      answer="A Noyce plugin is a folder with a noyce-plugin.json file. It can add colour themes, prompts for the / menu of the message box, terminal agents for the agent picker and panels that open beside a chat. You add plugins in Settings > Plugins on your desktop, and Noyce shows what each one adds and may access before it is turned on."
    >
      <script type="application/ld+json" dangerouslySetInnerHTML={{ __html: JSON.stringify(howto).replace(/</g, "\\u003c") }} />
      <section>
        <h2>{"How do I add a plugin?"}</h2>
        <ol>
          <li>{"Open Settings and choose Plugins. With none installed, select Add a plugin."}</li>
          <li>{"Choose where it comes from. Folder: pick the folder that holds noyce-plugin.json. Zip file: pick a .zip of that folder, up to 2 MB. Git address: paste an https:// or git@ address; leave Tag or commit empty to get the newest version tag."}</li>
          <li>{"Read the review. It lists every theme, prompt, agent, panel and MCP server, the exact command each agent or server runs, and what its panels may see."}</li>
          <li>{"Select Add and turn on, or Add, keep off. Cancel adds nothing."}</li>
        </ol>
        <p>{"If the plugin has a problem, Noyce names the field, says what is wrong and how to fix it, and adds nothing. Plugins that need a newer Noyce say which version they need."}</p>
      </section>
      <section>
        <h2>{"What can a plugin add?"}</h2>
        <ul>
          <li>{"Colour themes. Pick one in Settings > Appearance as the preset of the Light theme, the Dark theme or both. You can still change its background, foreground and accent. High contrast keeps Noyce's own colours. Noyce's own look stays the default."}</li>
          <li>{"Prompts. Type / in the message box to see them under Commands, for any agent. Picking one puts its text in the box to edit and send. For agents that run in a terminal, the Prompts button beside Open agent terminal sends one to the agent."}</li>
          <li>{"Agents. A plugin agent appears under From plugins in the agent picker of a new chat and runs in a terminal, like a terminal agent profile. It is shown as Not installed until its program is on your PATH."}</li>
          <li>{"Panels. Open one beside a chat with Add pane, under Plugin panels. Panels open in Noyce on your desktop."}</li>
          <li>{"MCP servers. While the plugin is on, Settings > MCP servers offers them under Servers your agents already have, with the exact command. Nothing runs until you import one."}</li>
        </ul>
      </section>
      <section>
        <h2>{"What keeps plugins safe?"}</h2>
        <ul>
          <li>{"Noyce never runs a plugin's code. Themes are colours, prompts are text, and a panel runs in a sandboxed frame."}</li>
          <li>{"An agent runs only the command you saw in the review. If a plugin's command or panel permissions change, it adds nothing until you turn it off and on again and approve the change."}</li>
          <li>{"Panels have no internet access, cannot change anything in Noyce and can only read what their permissions allow: the open chat's title and project, its changed files and line counts, or your colours. Diff text, files and secrets are never shared."}</li>
          <li>{"Plugin files must be inside the plugin folder: links, hidden files and files over 1 MB are refused, and a plugin is at most 200 files and 2 MB."}</li>
        </ul>
      </section>
      <section>
        <h2>{"How do I update, turn off or remove one?"}</h2>
        <p>{"Each installed plugin has a switch, Update and Remove. Update fetches the newest version tag of a git plugin, or reads its folder again, and shows the review before anything changes. Plugins added from a zip file update by adding the newer zip. Remove deletes the plugin's files; chats it started keep running."}</p>
      </section>
      <section>
        <h2>{"Where are example plugins?"}</h2>
        <p>{"The Noyce repository has three in examples/plugins: dusk-theme (a theme), review-kit (three prompts and an Aider agent) and diff-stats-panel (a panel showing the open chat's changed files). To write your own, see Writing a plugin."}</p>
      </section>
      <section>
        <h2>Related reading</h2>
        <p><a href="/docs/writing-plugins">Writing a plugin</a> · <a href="/docs/quick-actions">Quick actions</a> · <a href="/docs/workspace-layout">Workspace layout</a> · <a href="/docs/settings-reference">Settings reference</a> · <a href="/docs/mcp-servers">MCP servers</a></p>
      </section>
    </DocPage>
  );
}
