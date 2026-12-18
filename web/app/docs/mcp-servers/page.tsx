import Link from "next/link";
import DocPage from "../../../components/DocPage";
import { buildHowToJsonLd, pageMetadata } from "../../../lib/seo";

const path = "/docs/mcp-servers";
const title = "MCP servers: one list for Claude Code, Codex and Antigravity";

export const metadata = pageMetadata(
  path,
  "MCP Servers for Claude Code, Codex and Antigravity | Noyce",
  "Keep one list of MCP servers in Noyce, add them to each chat's agent, import the servers your agents already use and test them first.",
);

const howto = buildHowToJsonLd(
  "Add an MCP server to your agents with Noyce",
  "Add a server in Noyce settings, test it, and start a chat whose agent gets it.",
  [
    { name: "Open the settings", text: "Open Settings, then MCP servers." },
    { name: "Add the server", text: "Select Add server, enter a name, choose Command, HTTP or SSE, and fill in the command or address." },
    { name: "Enter values", text: "Add environment variables or headers, such as GITHUB_TOKEN or Authorization. Values go to your system's secure storage." },
    { name: "Choose the scope", text: "Keep All agents and All projects, or choose agents and project folders." },
    { name: "Test it", text: "Select Test. Noyce starts or connects to the server and lists its tools." },
    { name: "Start a chat", text: "Start a chat. Open Overview, MCP servers to see which servers the agent got." },
  ],
);

const problems: Array<{ title: string; message: string; fix: string }> = [
  {
    title: "The program is not found",
    message: "Noyce could not find the program \"npx\". Install it, or enter its full path in Command.",
    fix: "Install the program (Node.js brings npx, uv brings uvx), or type its full path. If you just installed it, restart Noyce so it sees the new PATH.",
  },
  {
    title: "The server stops while starting",
    message: "The server stopped with exit code 1 before it finished starting. Its last messages are below.",
    fix: "Read the lines Noyce shows under the message; saved values are hidden in them. They usually name a missing package, a missing variable or a failed sign-in. Fix that, save, and test again.",
  },
  {
    title: "The server does not answer in time",
    message: "The server did not answer within 45 seconds.",
    fix: "A server started with npx or uvx downloads itself the first time. Wait a minute and test again. If it still fails, run the same command in a terminal to see whether it starts.",
  },
  {
    title: "The sign-in is refused",
    message: "The server refused the sign-in (HTTP 401). Check the token or header values, save them again, and test.",
    fix: "The token in a header such as Authorization is wrong or expired. Enter the new value in the header's field and save. Many servers expect the value to start with Bearer and a space.",
  },
  {
    title: "Nothing answers at the address",
    message: "Nothing answers at this address (HTTP 404).",
    fix: "Check the URL. Many HTTP servers use a path ending in /mcp, and SSE servers one ending in /sse.",
  },
  {
    title: "A chat skipped a server",
    message: "Its saved value for GITHUB_TOKEN could not be read.",
    fix: "Open Settings, MCP servers, edit the server, enter the value again and save. Then restart the chat.",
  },
  {
    title: "The secure storage cannot be used",
    message: "Noyce could not save the values in your system's secure storage.",
    fix: "Unlock Credential Manager, Keychain or your keyring. On Linux, Noyce needs secret-tool (the libsecret-tools package) and a running Secret Service such as GNOME Keyring.",
  },
];

export default function Page() {
  return (
    <DocPage
      path={path}
      published="2026-12-05"
      title={title}
      answer="Noyce keeps one list of MCP servers and adds the enabled ones to the agent of each chat it starts, for that chat only, without changing the agents' own settings files. You can limit a server to some agents or project folders, import servers your agents already have, and test a server to see its tools before you rely on it."
    >
      <script type="application/ld+json" dangerouslySetInnerHTML={{ __html: JSON.stringify(howto).replace(/</g, "\\u003c") }} />

      <section>
        <h2>Add a server</h2>
        <ol>
          <li>Open Settings, then MCP servers, and select Add server.</li>
          <li>Enter a name. Agents see it in tool names (Claude Code shows <code>mcp__github__create_issue</code>), so use letters, numbers, - or _. The name <code>noyce</code> is kept for <Link href="/docs/mcp-tools">Noyce&apos;s own tools</Link>.</li>
          <li>Choose the type. <strong>Command</strong> is a program the agent starts, such as <code>npx</code> with the arguments <code>-y</code> and <code>@modelcontextprotocol/server-filesystem</code>, one argument per line. <strong>HTTP</strong> is a server you reach at an address. <strong>SSE</strong> is the older event-stream kind.</li>
          <li>Add environment variables (for a command) or headers (for an address), such as <code>GITHUB_TOKEN</code> or <code>Authorization</code>.</li>
          <li>Choose who gets it: All agents or chosen agents, and All projects or chosen folders. A chat in a chosen folder, a folder inside it, or a worktree of it counts.</li>
          <li>Select Test, then Add server.</li>
        </ol>
        <p>Changes reach chats you start or restart afterwards. A running chat keeps the servers it started with.</p>
      </section>

      <section>
        <h2>How each agent gets the servers</h2>
        <ul>
          <li><strong>Claude Code:</strong> every type. Noyce writes the servers into the config file it already gives Claude Code for the launch (<code>--mcp-config</code>), next to your own servers. The file holds <code>{"${NOYCE_MCP_...}"}</code> references, not values; the values reach Claude Code in its environment.</li>
          <li><strong>Codex:</strong> Command and HTTP servers, as <code>-c mcp_servers.&lt;name&gt;</code> options for that launch. Header values travel in the environment. Codex takes no SSE servers.</li>
          <li><strong>Antigravity with Phone and console approvals</strong> (<code>noyce protocol-approvals enable antigravity</code>): Command servers, with their values, for that chat only.</li>
          <li><strong>Antigravity in a terminal</strong> (the default): Antigravity reads only its own MCP list, <code>~/.gemini/config/mcp_config.json</code>, when it starts. Noyce writes the servers for that chat&apos;s folder there, marked as its own, and removes them when you turn them off; your own entries are left alone. Servers that need values are not written to that plain-text file. Settings shows an <code>agy mcp add</code> command for each one, with <code>&lt;value&gt;</code> where the value goes.</li>
          <li><strong>OpenCode and custom CLI agents:</strong> Noyce does not add servers to them. Add servers in their own settings.</li>
        </ul>
        <p>If an agent already has a server with the same name and the same command or address, Noyce leaves it to the agent&apos;s own settings. If the name is the same but the server differs, Noyce adds its copy as <code>name-noyce</code>.</p>
      </section>

      <section>
        <h2>See what a chat got</h2>
        <p>Open the chat&apos;s Overview and expand MCP servers. It lists each server the agent got, under the name the agent sees, and each server in scope that was left out, with the reason and what to do. The list is recorded when the chat starts, so restart the chat after you change a server.</p>
      </section>

      <section>
        <h2>Import servers your agents already use</h2>
        <p>Under Found in your agents&apos; settings, Noyce lists the servers in:</p>
        <ul>
          <li>Claude Code: <code>~/.claude.json</code> (user servers and each project&apos;s) and <code>.mcp.json</code> in your projects.</li>
          <li>Codex: <code>~/.codex/config.toml</code>, every <code>[mcp_servers.name]</code> table.</li>
          <li>Antigravity and Gemini CLI: <code>~/.gemini/config/mcp_config.json</code> and <code>~/.gemini/settings.json</code>.</li>
          <li>OpenCode: <code>~/.config/opencode/opencode.json</code> and <code>opencode.json</code> in your projects.</li>
          <li><Link href="/docs/plugins">Plugins</Link> you turned on that offer a server. Import one only if you trust its command.</li>
        </ul>
        <p>Each entry shows where it comes from. Import copies it into Noyce, with its values going to secure storage, and keeps a project entry limited to that project. Noyce never changes these files. A file Noyce cannot read is listed with the reason, such as a JSON or TOML mistake and its line.</p>
        <p>Values written as references, such as <code>{"${GITHUB_TOKEN}"}</code>, are copied as written; enter the real value after importing.</p>
      </section>

      <section>
        <h2>Test a server</h2>
        <p>Test starts the command, or connects to the address, then runs the MCP handshake (initialize and tools/list) for up to 45 seconds. It shows the number of tools and their names, or what went wrong and how to fix it. You can test a server while you edit it, before you save.</p>
      </section>

      <section>
        <h2>Where values are kept</h2>
        <p>Environment variable and header values go to your system&apos;s secure storage (Credential Manager on Windows, Keychain on macOS, Secret Service on Linux). On a Mac, a value too long for the Keychain (over about 2,000 characters, such as a service-account JSON file) is kept in a file in the Noyce data folder that only your user account can read. They are never shown again: the settings only say which keys have a saved value. Leave a field empty to keep its value, or type a new one to replace it. Noyce hides saved values in test output and never writes them to its logs.</p>
        <p>An agent and the servers it starts can read the values they are given, as with any MCP server. Codex receives command-server values as launch options, and agents in a WSL folder receive values through the <code>wsl.exe</code> command line.</p>
      </section>

      <section>
        <h2>Fix common problems</h2>
        {problems.map((p) => (
          <div key={p.title}>
            <h3>{p.title}</h3>
            <p>Noyce says: <em>{p.message}</em></p>
            <p>{p.fix}</p>
          </div>
        ))}
      </section>

      <section>
        <h2>Related reading</h2>
        <ul>
          <li><Link href="/docs/mcp-tools">Noyce tools for agents (MCP)</Link></li>
          <li><Link href="/docs/supported-agents">Supported agents</Link></li>
          <li><Link href="/docs/settings-reference">Settings reference</Link></li>
          <li><Link href="/docs/plugins">Plugins</Link></li>
        </ul>
      </section>
    </DocPage>
  );
}
