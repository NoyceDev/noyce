import DocPage from "../../../components/DocPage";
import { pageMetadata } from "../../../lib/seo";
import platformFacts from "../../../platforms.json";

const { facts } = platformFacts;

export const metadata = pageMetadata(
  "/docs/updates",
  "Update Noyce: Automatic Updates and Checking by Hand | Noyce",
  "How Noyce checks for new versions on Windows, macOS, Linux, npm and Homebrew, verifies Windows downloads, and how to turn automatic updates off."
);

export default function Page() {
  return (
    <DocPage
      path="/docs/updates" updated="2026-12-18"
      title="Update Noyce"
      answer="Noyce checks noyce.dev for a new version when it starts and every 6 hours. On the Windows desktop app it downloads the installer in the background, verifies it, and installs it when you choose Restart to update or quit the app. Setup then runs without questions, shows its progress and opens Noyce again. On macOS and Linux, and for the CLI from npm or Homebrew, it tells you a new version is out and how to get it. Settings > About has Check now and the switch for automatic checks."
    >
      <section>
        <h2>{"Check for an update"}</h2>
        <p>{"Open Settings > About. The first row shows your version and where updates stand. Select Check now to look again. Noyce says You have the latest version only after a check found nothing newer; before the first check it says Not checked yet."}</p>
        <ul>
          <li>{"Windows desktop app (from setup or Scoop): Noyce N is ready. Restart Noyce to install it, with a Restart to update button. The tray menu offers the same."}</li>
          <li>{"macOS and Linux desktop app: Noyce N is available, with Open downloads page. Download the new version from noyce.dev/downloads and install it over this one; your chats and settings stay."}</li>
          <li>{"CLI installed from npm: Noyce N is available, with the command npm install -g @noycedev/cli@latest and a Copy button. Run it in a terminal, then restart Noyce."}</li>
          <li>{"CLI installed with Homebrew: the same, with the command brew upgrade noyce."}</li>
          <li>{"Noyce installed from the AUR package noyce-bin: the same, with the command yay -S noyce-bin."}</li>
          <li>{"CLI downloaded on its own (a release archive or noyce.exe): Noyce N is available, with Open downloads page."}</li>
        </ul>
        <p>{"If the check fails, Noyce says Could not check for updates with the reason. Check your internet connection, then select Check now again."}</p>
      </section>
      <section>
        <h2>{"Turn automatic updates off"}</h2>
        <p>{"Turn off Update automatically (Check for updates automatically on macOS, Linux, npm and Homebrew installs) in Settings > About. Noyce then stops checking and downloading in the background; Check now still checks once when you ask, and downloads nothing. You can also set the environment variable NOYCE_AUTO_UPDATE=0 before starting Noyce."}</p>
      </section>
      <section>
        <h2>{"Which systems update automatically?"}</h2>
        <p>{`${facts.updates} The update list carries only the two Windows setups, Noyce-Setup.exe for x64 and Noyce-Setup-arm64.exe for Windows on ARM, and each Windows app downloads the one built for its processor. Every other install reads the same version number: macOS and Linux point you to the downloads page, and a CLI from npm or Homebrew, or the AUR package, gives you its update command. Scoop runs the same Windows setup, so a Scoop install updates in the app like any other. Noyce never downloads an installer your system cannot run. The Android app updates by installing the new APK.`}</p>
      </section>
      <section>
        <h2>{"How is a download checked?"}</h2>
        <p>{"On Windows, Noyce downloads only from noyce.dev and the NoyceDev/noyce GitHub releases, checks the file's SHA-256 against the update list, and checks its Ed25519 signature when the build carries a signing key. A file that fails a check is not installed. Downloads wait in the updates folder inside the Noyce data folder until you restart."}</p>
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
