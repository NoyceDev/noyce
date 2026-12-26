import DocPage from "../../../components/DocPage";
import type { ReactNode } from "react";
import { pageMetadata } from "../../../lib/seo";

export const metadata = pageMetadata(
  "/docs/cli-reference",
  "Noyce CLI Reference: Every noyce Command",
  "Every noyce command with its options: console, daemon, status, report, limits, integrate, worktree, session, worker, host, doctor and more."
);

function Cmd({ name, children }: { name: string; children: ReactNode }) {
  return (
    <>
      <h3><code>{name}</code></h3>
      {children}
    </>
  );
}

export default function Page() {
  return (
    <DocPage
      path="/docs/cli-reference" updated="2026-12-26"
      published="2026-12-05"
      title="Noyce CLI Reference"
      answer="The noyce command starts the app and its local daemon, reports usage and limits, sets up integrations, and scripts chats, worktrees and workers. Run noyce --help or noyce COMMAND --help for the same text. With no command, noyce opens the local console on port 41738."
    >
      <section>
        <h2>{"Before you start"}</h2>
        <ul>
          <li>{"The command is noyce. Older scripts that call the previous command name keep working for now; switch them to noyce."}</li>
          <li>{"--db PATH uses another SQLite database. The default is state.db in the Noyce data folder, ~/.noyce unless NOYCE_HOME is set."}</li>
          <li>{"Commands marked daemon need the Noyce daemon running, which it is while the desktop app is open. Others read the local database directly."}</li>
        </ul>
      </section>
      <section>
        <h2>{"Open and run Noyce"}</h2>
        <Cmd name="noyce console"><p>{"Starts the daemon if needed and opens the local console. noyce open does the same. --port sets the port (default 41738). If no daemon was running, the terminal stays busy running it."}</p></Cmd>
        <Cmd name="noyce daemon"><p>{"Runs the background daemon and local web console in the foreground, bound to 127.0.0.1 only. --port PORT (default 41738), --open opens the console. Press Ctrl+C to stop. If one is already running it says so and exits."}</p></Cmd>
        <Cmd name="noyce install"><p>{"Copies noyce into place and adds it to your PATH. On Windows it also creates Start menu and desktop shortcuts and starts Noyce at sign-in. On macOS and Linux it copies to ~/.local/bin/noyce only."}</p></Cmd>
        <Cmd name="noyce uninstall"><p>{"Removes what Noyce added outside its own folder: its Claude Code hooks, status line and MCP entry, and the noyce links on PATH that Noyce made. Then it prints how to remove the app for your system. --purge also deletes the Noyce data folder (chats, settings, projects, logs). See "}<a href="/docs/uninstall">Uninstall Noyce</a>{"."}</p></Cmd>
        <Cmd name="noyce launch AGENT"><p>{"Starts an agent in its own terminal session: claude (or claude-code), codex, antigravity (or agy), opencode, terminal (or shell), or generic-cli:PROGRAM for another CLI on your PATH. -r/--repo PATH (default: current folder), -m/--model MODEL. Prints the session ID with hints for attach and stop."}</p></Cmd>
        <Cmd name="noyce attach SESSION and noyce stop SESSION"><p>{"attach connects your terminal to a running agent session; Ctrl+C detaches and the agent keeps running. stop ends the session."}</p></Cmd>
        <Cmd name="noyce status"><p>{"Lists active agent sessions: ID, agent, surface, model, state and last activity. --limit N (default 10)."}</p></Cmd>
      </section>
      <section>
        <h2>{"Usage, limits and switching"}</h2>
        <Cmd name="noyce report"><p>{"Token usage, API-equivalent spend, cache savings and quota pools. --range today, 7d, 30d or all (default all). --plan-usd 20 adds plan value for a monthly price."}</p></Cmd>
        <Cmd name="noyce limits ACTION PROVIDER"><p>{"Exact limits read from the provider with the agent's own sign-in. ACTION is enable, disable, status or check (fetch once and print). PROVIDER is claude, codex or antigravity. While enabled, the daemon asks every minute; the token is never stored or logged. Noyce, not the agent\u2019s own app, uses your sign-in for this; the provider may not allow that, and it could affect your account. With enable claude, --no-refresh skips refreshing an expiring sign-in."}</p></Cmd>
        <Cmd name="noyce models"><p>{"Lists the models each signed-in agent CLI reports, with a status per agent such as signed_out or authenticated."}</p></Cmd>
        <Cmd name="noyce switch SESSION --model MODEL"><p>{"Moves an ongoing session to another model or agent with a local handoff."}</p></Cmd>
        <Cmd name="noyce resume SESSION"><p>{"Queues a Claude Code or Codex session at its usage limit to continue when the limit resets; Noyce needs a recent reading at the limit, as in Limits. The daemon reopens it and sends one message, \u201cThe usage limit has reset. Continue the task from where you stopped.\u201d, once, without changing its permissions (a Skip all permissions project resumes at Trust fully instead). Antigravity sessions cannot be queued. -p/--prompt accepts only continue, the default, so no chat text is stored while it waits."}</p></Cmd>
        <Cmd name="noyce policy"><p>{"Shows the switching policy. --set ask_first, automatic or deny_cross_provider changes it (Ask me, Automatically or Never in Settings)."}</p></Cmd>
      </section>
      <section>
        <h2>{"Integrations and approvals"}</h2>
        <Cmd name="noyce integrate claude"><p>{"Adds Noyce's hooks to Claude Code's settings.json: the guardrail, the limits status line, and phone and console approvals. It backs the file up once to settings.json.noyce.bak. --no-approvals skips the approval hooks, --remove takes Noyce's hooks out and leaves others. --mcp also adds (or with --remove, removes) the Noyce tools server in Claude Code's user config, ~/.claude.json, and says whether it was added or already there; agents Noyce starts get it without this. If you already have your own status line, Noyce keeps it and Claude limits stay unavailable."}</p></Cmd>
        <Cmd name="noyce protocol-approvals ACTION AGENT"><p>{"ACTION is enable, disable or status; AGENT is codex or antigravity. When enabled, new launches of that agent send approvals to the console and phone instead of the terminal. Off by default."}</p></Cmd>
        <Cmd name="noyce mcp-server"><p>{"Runs the Noyce tools for agents over stdio. Agents start it; you do not run it by hand. See Noyce tools for agents."}</p></Cmd>
      </section>
      <section>
        <h2>{"Scripting chats, worktrees and workers (daemon)"}</h2>
        <p>{"These commands talk to the running daemon and print a JSON result. Shared options: --json for a compact result on stdout, --dry-run to print the request without running it, -y/--yes to confirm a change, and --timeout-ms (default 10000, or 35000 for browser). Exit codes: 0 success, 2 needs --yes or bad input, 3 daemon not running or timed out, 4 daemon error."}</p>
        <Cmd name="noyce worktree"><p>{"status, merge, discard, archive and recover, each with --session ID. merge, discard and archive need --yes. recover reconciles a worktree changed outside Noyce: it forgets one whose folder was deleted (files are not restored) or records a new branch."}</p></Cmd>
        <Cmd name="noyce session"><p>{"list; launch --agent AGENT --repo PATH with optional --model, --profile and --worktree; resume --session ID; export ID prints a whole chat as Markdown for a manual handoff (--out FILE writes it to a file, --brief keeps only the handoff brief)."}</p></Cmd>
        <Cmd name="noyce worker"><p>{"Orchestration plans. list; create --title --repo --agent --prompt with optional --model, --effort, --session-id (lead chat) --max-concurrency 1 to 8 (default 2) and --budget USD; run --plan ID and cancel --plan ID, which need --yes. limit --plan ID with --usd USD or --none changes the spending limit. step checks, step pr or step merge with --worker ID (and --plan ID for a worker of a plan) takes the next step with a finished worker; pr, merge and limit need --yes."}</p></Cmd>
        <Cmd name="noyce turn -- COMMAND"><p>{"Runs a heavy command, such as a build or a long test, when no other one runs on this computer, with its own input, output and exit code. The next one starts when the command or its worker ends. When Noyce is closed the command simply runs. Without a command it shows who runs and who waits."}</p></Cmd>
        <Cmd name="noyce schedule"><p>{"list --session ID lists a chat's scheduled messages. create --session ID --prompt TEXT --delay-seconds N (default 60, up to one year) schedules one and prints its ID. cancel --id ID needs --yes and finds the chat from the ID; --session is optional."}</p></Cmd>
        <Cmd name="noyce jake"><p>{"Jake. status says what he is doing and what waits for you; on and off turn his work on tickets on and off; pause and resume hold new work back. start, cancel, approve and discard act on one task: approve sends its pull request and ticket comment. computer lists the computers he can run on, puts one first and keeps him there or lets him move. device lists who can read him, lets a new computer or phone in with its code, removes one, and keeps the recovery code."}</p></Cmd>
        <Cmd name="noyce target"><p>{"workspaces lists the folders you can open as a workspace: your home folder's, or those in --path. profiles lists account profiles, and tasks lists GitHub or Linear issues (--provider github or linear, --session ID)."}</p></Cmd>
        <Cmd name="noyce browser ACTION"><p>{"Asks the browser pane of a chat open in the desktop app to open (--url), list, text or screenshot (--tab). --session ID picks the chat. The app has up to 30 seconds to answer, and the command waits 35 seconds by default."}</p></Cmd>
        <Cmd name="noyce media"><p>{"Reads a video or a recording on this computer; needs ffmpeg. frame FILE TIME saves the frame at a time, such as 0:01.25, at full size. look FILE with --from, --to and --every (seconds between frames) saves sheets of a part and lists what changes in it. read FILE saves the sheets and a text with the changes and the transcript. Files go beside an attachment, else in the temp folder; --out chooses another place."}</p></Cmd>
      </section>
      <section>
        <h2>{"Headless host (daemon)"}</h2>
        <Cmd name="noyce account"><p>{"For a machine without the desktop app. login prints a GitHub sign-in link: open it on any device, sign in, and paste the code the page shows back into the terminal. The code works once; paste it within 5 minutes of opening the link. login --email ADDRESS signs in with a password instead, asked for without showing it in a terminal (in Git Bash on Windows, run it through winpty). logout signs out and turns phone access off. Both need the daemon running."}</p></Cmd>
        <Cmd name="noyce sign-in-code"><p>{"Prints this machine's sign-in sync code, for a VM or server you reach over SSH. Type it on the computer that approves this machine, under Settings > Machines > Sign-in sync. Says so when sign-in sync is off here or the machine has not synced with your account yet."}</p></Cmd>
        <Cmd name="noyce remote pair"><p>{"Prints the address of the web console and a QR code in the terminal, to open this machine on a phone or in a browser."}</p></Cmd>
        <Cmd name="noyce profile"><p>{"export writes a profile, its settings and its sign-ins to a file encrypted with a passphrase; import reads one on another machine."}</p></Cmd>
        <Cmd name="noyce host"><p>{"For a machine without the desktop app. status shows the host's identity, capabilities and paired devices. enroll --confirm turns on account Remote access; it needs a signed-in Noyce account on that machine, and says to run noyce account login or sign in from the Noyce app under Settings > Account when there is none. revoke removes all devices and turns Remote off, or --device ID removes one."}</p></Cmd>
      </section>
      <section>
        <h2>{"Diagnostics"}</h2>
        <Cmd name="noyce doctor"><p>{"Checks agent CLIs, Claude sign-in, limit sources, the Claude integration, the daemon, disk space and keep-awake. --json prints JSON, --network lists every address Noyce itself contacts. Exits 1 when a check fails. See Diagnostics."}</p></Cmd>
        <Cmd name="noyce evals handoff"><p>{"Scores how much context survives a handoff on built-in sample cases. --json, --dir FOLDER for your own cases, --no-save to skip storing the report. See Handoff evals."}</p></Cmd>
      </section>
      <section>
        <h2>{"Common errors"}</h2>
        <ul>
          <li>{"The Noyce daemon is not running: open the Noyce app, or run noyce daemon in another terminal, then retry."}</li>
          <li>{"This command changes data: add --yes to run it, or --dry-run to print the request without sending it."}</li>
          <li>{"Refusing implicit enrollment. Pass --confirm to enable remote access on this host."}</li>
          <li>{"unsupported agent: NAME: use claude, codex, antigravity, opencode, terminal or generic-cli:PROGRAM."}</li>
        </ul>
      </section>
      <section>
        <h2>Related reading</h2>
        <p><a href="/docs/getting-started">Getting started</a> · <a href="/docs/mcp-tools">Noyce tools for agents</a> · <a href="/docs/diagnostics">Diagnostics</a> · <a href="/docs/worktrees">Worktrees</a></p>
      </section>
    </DocPage>
  );
}
