import DocPage from "../../../components/DocPage";
import { pageMetadata } from "../../../lib/seo";

export const metadata = pageMetadata(
  "/docs/devices-and-targets",
  "Test on Devices: Android, iOS Simulator and SSH | Noyce",
  "Watch and control an Android phone or iOS Simulator beside a chat, read its logs and launch your app, and run agents on machines you reach over SSH."
);

export default function Page() {
  return (
    <DocPage
      path="/docs/devices-and-targets"
      updated="2026-12-19"
      published="2026-12-05"
      title="Test on Devices: Android, iOS and SSH"
      answer="The Device pane, opened from the Device row in a chat's Overview, shows a live Android phone or emulator or an iOS Simulator beside the chat, with its logs, screen layout and setup. Machines you reach over SSH are in Settings, under Machines."
    >
      <section>
        <h2>{"Where is it?"}</h2>
        <p>{"Open a chat, open Overview and select Device. The Device pane opens beside the chat. Choose Android or iOS at the top left and pick the device or simulator from the list next to it. Refresh devices looks for devices again, and Setup opens the setup checklist. You can also add the pane from the Add pane menu or the command palette."}</p>
        <p>{"Type your app's package name (Android) or bundle ID (iOS) in the bar under the toolbar. The chat's agent then works on that app, and Launch app opens it on the device."}</p>
      </section>
      <section>
        <h2>{"Android"}</h2>
        <p>{"Needs adb (Android platform tools) on your PATH or in your Android SDK folder, and a phone with USB debugging turned on, or a running emulator. The pane shows the screen live; click to tap, drag to swipe, and type to send keys. Back, Home and Recents are in the bar under the screen, with Screenshot, Logs (the recent log lines, with a note when the app crashed) and UI tree (the on-screen layout)."}</p>
        <p>{"When nothing is connected the pane says No device connected. Select Open setup guide: it lists what is missing, such as adb or an authorized device, and shows how to connect a phone over USB or pair one over Wi-Fi."}</p>
        <p>{"To pair over Wi-Fi with a QR code, open Setup, choose Wi-Fi, then QR code, and select Show QR code. On the phone open Developer options > Wireless debugging > Pair device with QR code and scan it. The pane says Waiting for the phone to scan, then Pairing, and connects the phone; the phone and the computer must be on the same Wi-Fi. The code works for 90 seconds and its password stays on your computer. Some networks, such as guest or office Wi-Fi and VPNs, block the discovery this needs; then choose Pairing code and type the address and code the phone shows under Pair device with pairing code."}</p>
        <p>{"A phone on Wi-Fi shows a Disconnect button in Setup. It stays paired, so next time it only needs to reconnect. The Use button next to the package name offers the app open on the phone, never the home screen or Settings."}</p>
      </section>
      <section>
        <h2>{"iOS"}</h2>
        <p>{"Needs a Mac with Xcode. Choose iOS, pick the simulator and type your app's bundle ID (for example com.example.myapp), then select Launch app; Logs shows its recent log lines. A simulator that is not running can be booted from Setup. Touch input and the UI tree also need idb (brew install facebook/fb/idb-companion and pip install fb-idb). With no simulators, create one in Xcode and select Refresh devices. On Windows and Linux the iOS side says iOS Simulator requires macOS."}</p>
      </section>
      <section>
        <h2>{"Can the agent use the phone itself?"}</h2>
        <p>{"Yes. The agent in a chat can drive the device picked in that chat's Device pane with the noyce_device tool: read the screen layout, take screenshots, tap, long-press, swipe, type, press Back or Home, wait for an element, install, launch, stop or clear the data of the chat's app, and read logs and check for crashes. The full list is in Noyce tools for agents."}</p>
        <p>{"The agent works only on what you picked. The device, the app and the project folder come from the pane, never from the agent: install, launch, stop and clear data act only on the bound package name or bundle ID, and an install file must be inside the chat's project folder. Text the agent types is never echoed back to it."}</p>
        <p>{"While the agent uses the device, a bar at the top of the pane says Agent is using this device with the current action, and Stop agent ends it. Turn control off in Settings > Agents with Let agents control devices; the agent can then still list devices, take screenshots and read the UI tree and logs, but cannot change anything."}</p>
      </section>
      <section>
        <h2>{"Can the agent see or use other app windows?"}</h2>
        <p>{"Not in this version. Noyce cannot capture another app's window or send it clicks and keys, so the Device pane has no Desktop tab. To show the agent a window, take a screenshot and attach it in the message box."}</p>
      </section>
      <section>
        <h2>{"From a phone or browser"}</h2>
        <p>{"Over Remote the Device pane only shows the screen and takes screenshots. Touch, logs, the UI tree, the app package name or bundle ID, Launch app and setup stay on the computer, and the pane says so."}</p>
      </section>
      <section>
        <h2>{"SSH"}</h2>
        <p>{"Open Settings and choose Machines (or select Manage machine in a chat's Overview). Save a machine you reach over SSH to run agents there, and forward one of its ports to this computer to open a dev server running there. Running agents on it is covered in the remote SSH guide linked below."}</p>
        <ol>
          <li>{"Under Add a machine, fill in Host (for example devbox.example.com), User and Port (optional; empty uses your SSH config) and Project folder on that machine, then select Add and test. The card shows whether it is reachable, the agents and tmux it found and when it was last tested; press Test to look again."}</li>
          <li>{"Under Forward a port, pick the Machine, type Port there and Port here (1 to 65535), then select Forward port."}</li>
          <li>{"The tunnel shows as localhost:PORT, the host and remote port, and its status. Select Close to end it."}</li>
        </ol>
        <p>{"Noyce runs your system ssh command in batch mode, with your SSH config and keys. It cannot answer a password prompt, so the host must accept key-based sign-in."}</p>
      </section>
      <section>
        <h2>{"Can agents run in a cloud sandbox?"}</h2>
        <p>{"Not in this version. Noyce has no cloud sandboxes. Agents run on this computer, or on a machine you reach over SSH, added in Settings, Machines."}</p>
      </section>
      <section>
        <h2>{"Where are MCP servers?"}</h2>
        <p>{"In Settings, under MCP servers. Add a server once and Noyce gives it to your agents each time they start. See the MCP servers guide."}</p>
      </section>
      <section>
        <h2>{"Errors"}</h2>
        <p>{"A failure shows as a line at the top of the pane, such as Could not list Android devices, with Fix in Setup to open the checklist of what is missing. Most failures mean a tool is missing (adb or Xcode), the phone has not allowed USB debugging, or the desktop app is not running."}</p>
      </section>
      <section>
        <h2>Related reading</h2>
        <p><a href="/docs/remote-ssh">Agents on a remote machine over SSH</a> · <a href="/docs/browser-pane">Browser pane</a> · <a href="/docs/mcp-tools">Noyce tools for agents</a> · <a href="/docs/proof">Proof</a> · <a href="/docs/orchestration-and-qa">Orchestration and QA</a></p>
      </section>
    </DocPage>
  );
}
