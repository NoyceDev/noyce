import DocPage from "../../../components/DocPage";
import { pageMetadata, buildHowToJsonLd } from "../../../lib/seo";
import { CopyCommand } from "../../components/CopyCommand";

export const metadata = pageMetadata(
  "/docs/diagnostics",
  "Diagnose Noyce Problems with noyce doctor",
  "Run noyce doctor or Settings > Diagnostics to check agent CLIs, sign-in, limit sources, hooks, the daemon and disk space, and list network use."
);

const howto = buildHowToJsonLd("Diagnose a Noyce problem", "Find out why an agent, limit or chat is not showing up in Noyce.", [
  { name: "Run doctor", text: "Open a terminal and run noyce doctor." },
  { name: "Read the failures", text: "Look for lines marked WARN or FAIL and follow the Fix line under each." },
  { name: "Re-read logs", text: "If numbers look stale, select Re-read in Settings > Advanced." },
  { name: "Check again", text: "Run noyce doctor again until every check shows OK." },
]);

export default function Page() {
  return (
    <DocPage
      path="/docs/diagnostics"
      published="2026-12-05"
      title="Diagnose Problems with Doctor and Settings Diagnostics"
      answer="noyce doctor checks everything Noyce depends on: the agent CLIs, the Claude sign-in, where limits come from, the Claude Code hook, the daemon, disk space and keep-awake. Each check prints OK, WARN or FAIL with a fix. Settings > Diagnostics shows the same checks in the app."
    >
      <script type="application/ld+json" dangerouslySetInnerHTML={{ __html: JSON.stringify(howto).replace(/</g, "\\u003c") }} />
      <section>
        <h2>{"Run it"}</h2>
        <CopyCommand command="noyce doctor" />
        <p>{"The report starts with the Noyce data folder and database, lists each check as [OK], [WARN] or [FAIL] with a Fix line, then points to Settings > Agents in the app for agent setup, and ends with the agent log folders it found. It exits with code 1 when a check fails. Add --json for machine-readable output. When the daemon is running, doctor shows the daemon's own report."}</p>
      </section>
      <section>
        <h2>{"What does each check mean?"}</h2>
        <ul>
          <li>{"Agent CLIs: claude, codex, agy and opencode, found on PATH or in the folders their installers use, answer --version within 2 seconds. A CLI that is found but cannot start counts as not found. WARN when none is found: install an agent, then refresh or restart Noyce."}</li>
          <li>{"Claude sign-in: the Claude Code sign-in exists and has not expired. WARN within 30 minutes of expiry, FAIL when it expired without a refresh. Run claude to sign in again."}</li>
          <li>{"Limit sources: where each agent's limits come from and how old the last reading is. Readings older than 15 minutes are stale."}</li>
          <li>{"Claude integration: the Noyce hook and limits status line are in Claude Code's settings. Fix with noyce integrate claude."}</li>
          <li>{"Daemon: WARN when it is not running. FAIL when its record exists but it does not answer: quit Noyce and start it again."}</li>
          <li>{"Disk space: WARN under 5 GB available in the Noyce data folder or the repository, FAIL under 100 MB."}</li>
          <li>{"Keep-awake: WARN when keep-awake cannot work, for example when NOYCE_KEEP_AWAKE=0 is set or systemd-inhibit is missing on Linux."}</li>
          <li>{"Data folder: shown only while data still sits in an older folder. Quit any older version of the app, then start Noyce to finish the move."}</li>
        </ul>
      </section>
      <section>
        <h2>{"In the app"}</h2>
        <p>{"Settings > Diagnostics lists the same checks under Checks, problems first. Each shows what Noyce found and a status: OK, Needs attention (WARN in the terminal) or Problem (FAIL). A check that is not OK also shows its To fix line, with any command to run. After you fix something, select Check again to run the checks again. Handoff quality on the same page runs the handoff evals."}</p>
      </section>
      <section>
        <h2>{"Which network addresses does Noyce use?"}</h2>
        <CopyCommand command="noyce doctor --network" />
        <p>{"Lists every destination Noyce itself contacts, marked ON, OFF or ON REQUEST for this install, with its purpose: the update check and update downloads on noyce.dev and GitHub, the phone console refresh, your account, the desktop summary, usage history backup and sign-in sync on the account service, the Remote relay at relay.noyce.dev, the notification service, exact Claude limits from api.anthropic.com and exact Codex limits from chatgpt.com, problem reports, the price list, Wi-Fi Android debugging, the sign-in service, and GitHub, GitLab, Bitbucket, a clone URL you enter, Jira, Linear, Slack, Discord, Spotify, SSH hosts, your Kubernetes cluster and your container engines when you use them. Agents contact their own providers separately."}</p>
      </section>
      <section>
        <h2>{"Other fixes"}</h2>
        <ul>
          <li>{"Numbers look stale: Settings > Advanced > Re-read agent logs."}</li>
          <li>{"An agent does not appear: run it once in its own terminal, then check Settings > Agents for steps marked Needed."}</li>
          <li>{"Claude Code in WSL shows no limits or approvals: Settings > Agents > WSL > Set up for that distribution."}</li>
        </ul>
      </section>
      <section>
        <h2>Related reading</h2>
        <p><a href="/docs/handoff-evals">Handoff evals</a> · <a href="/docs/cli-reference">CLI reference</a> · <a href="/docs/settings-reference">Settings reference</a> · <a href="/docs/privacy">Privacy</a></p>
      </section>
    </DocPage>
  );
}
