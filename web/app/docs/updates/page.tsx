import DocPage from "../../../components/DocPage";
import { pageMetadata } from "../../../lib/seo";
import platformFacts from "../../../platforms.json";

const { facts } = platformFacts;

export const metadata = pageMetadata(
  "/docs/updates",
  "Update Noyce: Automatic Updates and Checking by Hand",
  "How Noyce updates itself on Windows, macOS, Linux and Android, checks each download, and goes back when a version does not work."
);

export default function Page() {
  return (
    <DocPage
      path="/docs/updates"
      updated="2026-12-25"
      published="2026-12-05"
      title="Update Noyce"
      answer="Noyce looks for a new version on noyce.dev when it starts and every 6 hours, downloads it in the background and checks it. It installs when you choose Restart to update or quit Noyce, never while you work. The version you had is kept until the new one has started, and comes back if it does not. Settings > About has Check now, Go back and the switch for automatic updates."
    >
      <section>
        <h2>{"Check for an update"}</h2>
        <p>{"Open Settings > About. The first row shows your version and where updates stand. Select Check now to look again. Noyce says You have the latest version only after a check found nothing newer; before the first check it says Not checked yet."}</p>
        <ul>
          <li>{"Windows, macOS and Linux desktop app: Noyce N is ready, with a Restart to update button. The tray menu offers the same."}</li>
          <li>{"macOS, when Noyce still runs from the disk image: Move to Applications comes first, because Noyce cannot replace itself there."}</li>
          <li>{"Linux, installed from the deb: Install update. Your system asks for your password, then Noyce opens again."}</li>
          <li>{"Command line from npm or Homebrew: Update now, which runs npm install -g @noycedev/cli@latest or brew upgrade noyce for you. npm on Windows cannot replace a program that runs, so there Noyce shows the command: close Noyce first, then run it."}</li>
          <li>{"Command line downloaded on its own: run noyce update in a terminal. A Noyce that runs in the background starts again as the new version by itself, and agents that work go on. From 2.7.0 or older, restart it yourself this once."}</li>
          <li>{"Android app: Noyce N is ready. Android asks once whether Noyce may install its own updates. From Android 12 on it asks nothing more; older versions ask each time. Noyce closes, and you open it again. The iPhone web app and the website are always current."}</li>
        </ul>
        <p>{"If the check fails, Noyce says Could not check for updates with the reason. Check your internet connection, then select Check now again."}</p>
      </section>
      <section>
        <h2>{"Turn automatic updates off"}</h2>
        <p>{"Turn off Update automatically in Settings > About (Check for updates automatically for a command line install). Noyce then stops checking and downloading in the background; Check now still checks once when you ask, and downloads nothing. You can also set the environment variable NOYCE_AUTO_UPDATE=0 before starting Noyce."}</p>
      </section>
      <section>
        <h2>{"What if a new version does not work?"}</h2>
        <p>{"If the new version does not start, Noyce puts the one before it back, opens it and tells you. It then waits for the next version instead of trying the same one again. If it starts but something you need is broken, choose Go back in Settings > About, or run noyce update --back for the command line on its own. Your chats and settings stay."}</p>
      </section>
      <section>
        <h2>{"Can an update cost me my chats?"}</h2>
        <p>{"No update may. Before a new version changes how your chats are stored, it keeps a copy of them on your computer. If the change fails or the computer stops in the middle, your chats are as they were. When there is too little room for the copy, Noyce says how much it needs and leaves everything as it is."}</p>
        <p>{"Settings > About lists the copies with their date and size. You can go back to one or delete it, and what you have at that moment is kept beside it. The newest two copies stay for 30 days. If you go back to an earlier version of Noyce, it offers the copy that fits. In a terminal, noyce copies lists them and noyce copies use goes back to one."}</p>
        <p>{"A chat you delete stays in the copies that already hold it, until they go. Noyce says so when you delete a chat. To remove it there too, delete those copies in Settings > About. Going back to a copy brings back the chats you deleted since then."}</p>
      </section>
      <section>
        <h2>{"Which systems update automatically?"}</h2>
        <p>{`${facts.updates} Scoop runs the same Windows setup, so a Scoop install updates in the app like any other. If your account may not change the folder Noyce is in, Noyce says so and names the person to ask: whoever installed it. A build you made yourself, or one from the AUR, is only told that a new version is out.`}</p>
      </section>
      <section>
        <h2>{"How is a download checked?"}</h2>
        <p>{"Noyce downloads only from noyce.dev and the NoyceDev/noyce GitHub releases, checks the file's SHA-256 against the update list, and checks its Ed25519 signature. A file that fails a check is never installed. Downloads wait in the updates folder inside the Noyce data folder until you restart."}</p>
      </section>
      <section>
        <h2>{"What leaves my computer?"}</h2>
        <p>{"The update check reads one small file from noyce.dev. Run noyce doctor --network to see every address Noyce contacts and whether it is on."}</p>
      </section>
      <section>
        <h2>Related reading</h2>
        <p><a href="/docs/getting-started">Getting started</a> · <a href="/docs/diagnostics">Diagnostics</a> · <a href="/docs/android-app">Android app</a> · <a href="/changelog">Changelog</a></p>
      </section>
    </DocPage>
  );
}
