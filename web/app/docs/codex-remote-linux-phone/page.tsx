import Link from "next/link";
import DocPage from "../../../components/DocPage";
import { buildHowToJsonLd, pageMetadata } from "../../../lib/seo";

const path = "/docs/codex-remote-linux-phone";

export const metadata = pageMetadata(
  path,
  "Control Codex on a Linux Host From Your Phone | Noyce",
  "OpenAI documents Codex remote access for Mac and Windows hosts. Noyce runs Codex on a Linux machine and lets a phone reach it, encrypted end to end.",
);

const howto = buildHowToJsonLd(
  "Control Codex on a Linux machine from your phone",
  "Install Noyce on the Linux machine, turn on phone access and sign in on the phone with the same account.",
  [
    { name: "Install and sign in to Codex", text: "Install the Codex CLI on the Linux machine and run codex login." },
    { name: "Install Noyce", text: "Install the Noyce .deb package from the downloads page and open it." },
    { name: "Sign in to a Noyce account", text: "Open Settings, Account and sign in." },
    { name: "Turn on phone access", text: "Open Settings, Devices and phone and turn on Use this desktop from your phone." },
    { name: "Sign in on the phone", text: "Install the Android app or open the web app in a phone browser, and sign in with the same account." },
    { name: "Start a Codex chat", text: "Start a Codex chat in a project folder from the desktop or from the phone." },
  ],
);

export default function Page() {
  return (
    <DocPage
      path={path}
      updated="2026-12-19"
      published="2026-12-18"
      title="Control Codex on a Linux host from your phone"
      answer="OpenAI documents Codex remote access for hosts on macOS and Windows, not Linux. Noyce runs on the Linux machine, starts the official Codex CLI there, and lets your phone read the chat, send prompts and answer approvals over an end-to-end encrypted relay. The Linux machine has to stay on and online."
    >
      <script type="application/ld+json" dangerouslySetInnerHTML={{ __html: JSON.stringify(howto).replace(/</g, "\\u003c") }} />

      <section>
        <h2>What OpenAI supports today</h2>
        <p>Checked on 18 December 2026. OpenAI&apos;s <a href="https://learn.chatgpt.com/docs/remote-connections">remote connections guide</a> says remote access &quot;supports hosts running the ChatGPT desktop app on macOS and Windows&quot;. In a <a href="https://community.openai.com/t/feature-request-add-codex-remote-support-for-linux-or-hide-unsupported-qr-pairing/1391021">community request for Linux hosts</a>, OpenAI&apos;s support account replied on 8 September 2026 that Remote &quot;is currently documented for Mac and Windows hosts&quot; and &quot;We don&apos;t have a timeline to share.&quot;</p>
        <p>In a <a href="https://community.openai.com/t/support-for-self-hosted-linux-as-a-codex-remote-execution-host/1403130">second thread</a>, on 14 October 2026, the same account described the current setup as &quot;a Mac or Windows host, which can connect to your Linux server over SSH&quot;. So a Linux server can do the work, but the phone still talks to a Mac or Windows computer.</p>
      </section>

      <section>
        <h2>Set up a Linux desktop</h2>
        <ol>
          <li>Install the Codex CLI and run <code>codex login</code>. Noyce uses your own Codex sign-in and plan.</li>
          <li>Install Noyce from the <Link href="/downloads">downloads page</Link> (a <code>.deb</code> package for x64) and open it.</li>
          <li>Open Settings, Account and sign in to a Noyce account.</li>
          <li>Open Settings, Devices and phone and turn on Use this desktop from your phone. Signing in does not turn it on by itself.</li>
          <li>On the phone, install the <a href="/docs/android-app">Android app</a> or open the <a href="/console">web app</a> in a browser, and sign in with the same account.</li>
          <li>Start a Codex chat in a project folder, from the desktop or from the phone.</li>
        </ol>
      </section>

      <section>
        <h2>Use the command line on a Linux machine</h2>
        <p>A server with no desktop does every step from a terminal. Install the CLI, run the daemon in one terminal or as a service, then sign in and enroll the host from another:</p>
        <pre tabIndex={0}><code>{`npm install -g @noycedev/cli
noyce daemon
noyce account login
noyce host enroll --confirm
noyce host status
noyce remote pair`}</code></pre>
        <p><code>noyce daemon</code> listens on 127.0.0.1 only. <code>noyce account login</code> prints a GitHub sign-in link: open it on any device (the server needs no browser), sign in, and paste the code the page shows back into the terminal within 5 minutes. An account made with an email address signs in with <code>noyce account login --email ADDRESS</code> instead, which asks for the password without showing it. Signing in turns nothing on. <code>noyce host enroll --confirm</code> turns on phone access for the account and is refused until a Noyce account is signed in on that machine. <code>noyce host status</code> shows the host and its paired devices, <code>noyce remote pair</code> prints a link and a QR code to open on the phone, and <code>noyce host revoke</code> removes every device and turns phone access off.</p>
      </section>

      <section>
        <h2>What the phone can do with Codex</h2>
        <ul>
          <li>Read the chat and its history, and see new replies as they arrive.</li>
          <li>Send a prompt, start a new Codex chat in a folder you pick, or interrupt a turn.</li>
          <li>Browse the chat&apos;s changes and files read-only, and open the agent terminal.</li>
          <li>Answer Codex approval prompts, once you have run <code>noyce protocol-approvals enable codex</code>. It applies to chats started after that, and nothing is approved for you.</li>
        </ul>
      </section>

      <section>
        <h2>Limits to know</h2>
        <ul>
          <li>Codex runs on your Linux machine, under your Codex plan. This is not a cloud agent: when the machine is off, asleep or offline, the phone cannot reach it. Keep this computer awake for your phone, in Settings, stops it sleeping.</li>
          <li>While the machine is off, the phone can still read its own encrypted copy of the last 30 chats, with secrets redacted. It cannot send anything until the machine is back.</li>
          <li>Every device signed in to your account can reach an enrolled host.</li>
          <li>Chats travel through a relay that carries only encrypted data. Testing on real phones and an independent security review of Remote are still open.</li>
          <li>The Linux desktop package is built for x64. Linux on arm64 has the CLI only, and hands-on testing of the Linux desktop app has been limited. The installers are not code-signed.</li>
        </ul>
      </section>

      <section>
        <h2>Related reading</h2>
        <p><a href="/docs/remote-access">Remote access</a> · <a href="/docs/approve-from-phone">Approve from your phone</a> · <a href="/docs/offline-chats">Offline chats on your phone</a> · <a href="/docs/remote-ssh">Agents on a remote machine over SSH</a> · <a href="/docs/cli-reference">CLI reference</a></p>
      </section>
    </DocPage>
  );
}
