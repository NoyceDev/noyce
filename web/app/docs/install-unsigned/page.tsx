import DocPage from "../../../components/DocPage";
import { pageMetadata } from "../../../lib/seo";
import platformFacts from "../../../platforms.json";

const { facts } = platformFacts;

export const metadata = pageMetadata(
  "/docs/install-unsigned",
  "Fix \"Noyce is damaged\" on macOS and Windows SmartScreen",
  "Check the download, then open it once: Open Anyway or xattr on macOS, More info and Run anyway on Windows, and the Linux package steps."
);

export default function Page() {
  return (
    <DocPage
      path="/docs/install-unsigned"
      updated="2026-12-18"
      published="2026-12-17"
      title="Open Noyce the first time"
      answer="Noyce is open source and its installers are not yet signed with an Apple Developer ID or a Microsoft code-signing certificate, so macOS and Windows warn the first time you open it. Check the download against the published SHA-256 checksum, then allow it once: on macOS with Open Anyway in Privacy & Security or one Terminal command, on Windows with More info and Run anyway. You only do this once per install; updates do not ask again on Windows."
    >
      <section>
        <h2>{"1. Check the download"}</h2>
        <p>{"Each release publishes SHA-256 checksums (the SHA256SUMS file on the downloads page and on the GitHub release). Compare the file you downloaded with its line there before allowing it:"}</p>
        <ul>
          <li>{"macOS: shasum -a 256 ~/Downloads/Noyce-*.dmg"}</li>
          <li>{"Windows (PowerShell): Get-FileHash $HOME\\Downloads\\Noyce-Setup*.exe"}</li>
          <li>{"Linux: sha256sum ~/Downloads/noyce-desktop_*_amd64.deb"}</li>
        </ul>
        <p>{"If the value does not match, delete the file and download it again from noyce.dev/downloads or the GitHub release."}</p>
      </section>
      <section>
        <h2>{"2. macOS: \"Noyce is damaged\" or \"Apple could not verify Noyce\""}</h2>
        <p>{"Open the .dmg and drag Noyce to Applications first, then open it once from Applications. macOS blocks apps from the internet that are not notarized by Apple. Either way below allows Noyce; you need only one."}</p>
        <ul>
          <li>{"From System Settings: after the warning, open System Settings > Privacy & Security, scroll to Security, and click Open Anyway next to the message about Noyce. Confirm with your password, then click Open. (On macOS 15 and later, right-click > Open no longer offers this; use Settings.)"}</li>
          <li>{"From Terminal, if macOS says Noyce is damaged and can't be opened: run xattr -dr com.apple.quarantine /Applications/Noyce.app and open Noyce again. This removes the download mark macOS put on the app; the app itself is unchanged."}</li>
          <li>{"If it still says damaged (some Apple silicon Macs): sign it on your own Mac with codesign --force --deep --sign - /Applications/Noyce.app, then open it. The - makes a local, ad-hoc signature that only this Mac trusts. It needs the Xcode command line tools; macOS offers to install them the first time you run codesign."}</li>
        </ul>
        <p>{"The command-line archive (noyce-v*-darwin-*.tar.gz) is the same: after unpacking, run xattr -d com.apple.quarantine ./noyce. The install script (curl -fsSL https://noyce.dev/downloads/install.sh | bash) and npm install -g @noycedev/cli do not add the download mark, so they need neither step."}</p>
      </section>
      <section>
        <h2>{"3. Windows: \"Windows protected your PC\""}</h2>
        <p>{"Microsoft Defender SmartScreen shows this for installers without a code-signing certificate that few people have run yet. Click More info, check that the app is Noyce-Setup.exe (or Noyce-Setup-arm64.exe on a Windows on ARM PC), then click Run anyway. Setup installs for your account only and does not ask for administrator permission."}</p>
        <ul>
          <li>{"If Run anyway is missing, your organization may block unsigned apps; ask your IT team, or use npm install -g @noycedev/cli for the command-line version."}</li>
          <li>{"For the zip: right-click it > Properties, tick Unblock at the bottom of the General tab, click OK, then extract it. Otherwise Windows warns for each program inside."}</li>
          <li>{"Updates that Noyce installs for you are checked against Noyce's own update signature before they run, and do not show SmartScreen again."}</li>
        </ul>
      </section>
      <section>
        <h2>{"4. Linux"}</h2>
        <ul>
          <li>{"Debian or Ubuntu: sudo apt install ./noyce-desktop_VERSION_amd64.deb with the file name you downloaded. apt installs local packages without a signature prompt."}</li>
          <li>{"The desktop zip or a CLI archive: unpack it, then chmod +x noyce-desktop (or noyce) if your archive tool dropped the execute bit."}</li>
        </ul>
      </section>
      <section>
        <h2>{"Why are the installers not signed?"}</h2>
        <p>{`Noyce does not have an Apple Developer ID yet. ${facts.signing} Every release is built in public CI from the tagged source, its checksums are published with it, and the Windows updater accepts only installers signed with Noyce's own update key.`}</p>
      </section>
    </DocPage>
  );
}
