import DocPage from "../../../components/DocPage";
import { buildHowToJsonLd, pageMetadata } from "../../../lib/seo";

const path = "/docs/always-on-agents-from-phone";

export const metadata = pageMetadata(
  path,
  "Reach Your Agents From Your Phone, Computer Off | Noyce",
  "Run Noyce on a server or VM that stays on, so your phone reaches its agents directly while your laptop is off, asleep or offline.",
);

const howto = buildHowToJsonLd(
  "Keep agents reachable from your phone with your computer off",
  "Use Always on from your phone on an SSH machine card in Settings, Machines, or install Noyce headless manually on a server.",
  [
    { name: "Add the server in Settings, Machines", text: "Add your SSH machine and press Test so Noyce verifies SSH access and installed agents." },
    { name: "Select Always on from your phone", text: "Review the single confirmation listing the matching Noyce version, checksum verification, background service (systemd + linger, launchd, Windows scheduled task, or tmux fallback), one-time code sign-in, Remote enrollment, and optional agent sign-in sync." },
    { name: "Sign the server in with a one-time code", text: "Open the link from the card in your browser, sign in, and paste the one-time code back within 5 minutes. Your desktop session token is never copied." },
    { name: "Use it from your phone", text: "Open the Android app or the web app, signed in to the same account, and pick the server directly while your laptop is off." },
  ],
);

export default function Page() {
  return (
    <DocPage
      path={path}
      updated="2026-12-26"
      published="2026-12-20"
      title="Reach your agents from your phone with your computer off"
      answer="Noyce Remote connects your phone to Noyce on a machine, not to a cloud service. If that machine is your laptop, the phone loses it when the laptop is off, asleep or offline, and so does every SSH machine the laptop runs chats on. To keep agents reachable all the time, run Noyce itself on a server or VM that stays on. Your phone then connects to the server directly, and the laptop can be off."
    >
      <script type="application/ld+json" dangerouslySetInnerHTML={{ __html: JSON.stringify(howto).replace(/</g, "\\u003c") }} />

      <section>
        <h2>Why the laptop has to be on today</h2>
        <p>{"When you add a server under Settings, Machines, Noyce on your laptop reaches it over SSH. Your phone talks to the laptop, and the laptop talks to the server. An agent running on the server in tmux keeps working while the laptop is off, but nothing can pass your messages to it or bring its replies back until the laptop is on again."}</p>
        <p>{"Running Noyce on the server removes the laptop from that path. The server becomes a desktop of its own in your account, and your phone reaches it through the same end-to-end encrypted relay."}</p>
      </section>

      <section>
        <h2>One-button setup from Settings, Machines</h2>
        <p>{"If the server is already listed as an SSH machine under Settings, Machines, you do not need to run commands by hand:"}</p>
        <ol>
          <li>{"Open Settings, Machines and select Always on from your phone on that server's card."}</li>
          <li>{"Review the single confirmation listing every step: installing the matching Noyce version verified against release SHA-256 checksums, setting up a persistent background service (systemd user service with linger on Linux, launchd on macOS, scheduled task on Windows, or tmux fallback), signing the server in with a one-time code, enrolling it for Remote on 127.0.0.1 only, and optionally turning on agent sign-in sync."}</li>
          <li>{"Confirm to install and start the service. When the card shows a sign-in link, open it in your browser, sign in, and paste the one-time code back within 5 minutes. Your desktop's own session token is never copied to the server."}</li>
          <li>{"Once enrolled, the card shows Always on: Running with the version, service type and last seen time. Use Turn off at any time to revoke Remote, stop and remove the service, and remove what Noyce installed."}</li>
        </ol>
      </section>

      <section>
        <h2>Manual setup on the server</h2>
        <p>{"Any Linux, macOS or Windows machine that stays on works: a cloud VM, a home server or a spare computer. Every step runs in a terminal on that machine; it needs no browser or screen."}</p>
        <ol>
          <li>{"Install the agents you want and sign in to each one on the server, for example claude, then codex login. If the server is already under Settings, Machines, the machine card shows which agents are ready, and sign-in sync can copy your sign-ins there."}</li>
          <li>{"Install Noyce:"}<pre tabIndex={0}><code>{"npm install -g @noycedev/cli"}</code></pre></li>
          <li>{"Start it in headless mode. It opens no windows, turns Remote on by default and shows your phone every chat on the server. Run it in tmux, or as a service, so it keeps running after you log out:"}<pre tabIndex={0}><code>{"tmux new -s noyce\nnoyce daemon --headless"}</code></pre>{"Detach from tmux with Ctrl+B then D. noyce doctor --headless checks the server first."}</li>
          <li>{"From a second terminal, sign in to your Noyce account. It prints a link: open it on any device, sign in, and paste the code the page shows back into the terminal within 5 minutes."}<pre tabIndex={0}><code>{"noyce account login"}</code></pre></li>
          <li>{"Turn on Remote for the server. Signing in alone turns nothing on:"}<pre tabIndex={0}><code>{"noyce host enroll --confirm\nnoyce host status"}</code></pre></li>
          <li>{"On your phone, open the Android app or the web app, signed in to the same account. The server appears as a desktop: pick it, then start a chat in one of its folders or open one that is running."}</li>
        </ol>
      </section>

      <section>
        <h2>Keep it running after a reboot</h2>
        <p>{"tmux ends when the server restarts. On Linux, a systemd user service starts Noyce again on its own. Save this as ~/.config/systemd/user/noyce.service, with ExecStart set to the path that command -v noyce prints:"}</p>
        <pre tabIndex={0}><code>{"[Unit]\nDescription=Noyce\n\n[Service]\nExecStart=/usr/local/bin/noyce daemon --headless\nRestart=on-failure\n\n[Install]\nWantedBy=default.target"}</code></pre>
        <p>{"Then turn it on, and let it run while you are logged out:"}</p>
        <pre tabIndex={0}><code>{"systemctl --user daemon-reload\nsystemctl --user enable --now noyce\nloginctl enable-linger $USER"}</code></pre>
      </section>

      <section>
        <h2>Things to know</h2>
        <ul>
          <li>{"Chats you start on the laptop over SSH belong to the laptop. Start chats on the server's own Noyce, from the phone or the server, to reach them with the laptop off."}</li>
          <li>{"The agents run under your own plans on the server, and their limits and costs count there."}</li>
          <li>{"Every device signed in to your account can reach an enrolled server. noyce host revoke turns Remote off for it and disconnects every device at once. After you removed a lost device everywhere, each device first needs your yes: noyce host status shows its code, and noyce host let-in <code> lets it in."}</li>
          <li>{"Noyce on the server listens on 127.0.0.1 only. Nothing opens a port; the phone reaches it through the encrypted relay."}</li>
          <li>{"To keep a laptop reachable instead, turn on Keep this computer awake for your phone in Settings, Account. It stops the laptop sleeping while Noyce runs, but not shutting down or losing its network."}</li>
        </ul>
      </section>

      <section>
        <h2>Related reading</h2>
        <p><a href="/docs/remote-access">Remote access</a> · <a href="/docs/remote-ssh">Agents on a remote machine over SSH</a> · <a href="/docs/codex-remote-linux-phone">Codex on a Linux host from your phone</a> · <a href="/docs/prompt-from-phone">Prompt from your phone</a> · <a href="/docs/cli-reference">CLI reference</a></p>
      </section>
    </DocPage>
  );
}
