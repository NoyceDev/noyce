import DocPage from "../../../components/DocPage";
import { pageMetadata } from "../../../lib/seo";

export const metadata = pageMetadata(
  "/docs/devices-and-targets",
  "Test on Devices: Android, iOS Simulator and SSH | Noyce",
  "Let agents read Android logs, launch an app in the iOS Simulator, and run on machines you reach over SSH."
);

export default function Page() {
  return (
    <DocPage
      path="/docs/devices-and-targets"
      published="2026-12-05"
      title="Test on Devices: Android, iOS and SSH"
      answer="The Devices section in a chat's Overview connects Noyce to an Android phone or emulator and an iOS Simulator. Machines you reach over SSH are in Settings, under Machines."
    >
      <section>
        <h2>{"Where is it?"}</h2>
        <p>{"Open a chat, open Overview and expand Devices. Choose a tab: Android or iOS. The refresh button next to the tabs looks for devices again. These tools run on the desktop app."}</p>
      </section>
      <section>
        <h2>{"Android"}</h2>
        <p>{"Needs adb (Android platform tools) on your PATH and USB debugging turned on, or a running emulator. Pick the Device, then Show recent logs or Show screen layout to read its log lines and on-screen layout. When nothing is connected Noyce says No Android phone or emulator is connected. Plug in a phone with USB debugging on, or start an emulator, then press Refresh."}</p>
      </section>
      <section>
        <h2>{"iOS"}</h2>
        <p>{"Needs a Mac with Xcode. Pick the Simulator, type your App bundle ID (for example com.example.myapp), then select Launch app or Show recent logs. With no simulators, create one in Xcode and press Refresh."}</p>
      </section>
      <section>
        <h2>{"Can the agent use the phone itself?"}</h2>
        <p>{"Yes. The agent in a chat can drive the device picked in that chat's Device pane with the noyce_device tool: read the screen layout, take screenshots, tap, swipe, type, and install, launch or stop the chat's app. You see every action in the pane. Turn it off in Settings with Let agents control devices. The full list is in Noyce tools for agents."}</p>
      </section>
      <section>
        <h2>{"Can the agent see or use other app windows?"}</h2>
        <p>{"Not in this version. Noyce cannot capture another app's window or send it clicks and keys, so Devices has no Desktop tab. To show the agent a window, take a screenshot and attach it in the message box."}</p>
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
        <p>{"Not in this version. Noyce has no cloud sandboxes, so Devices has no Cloud tab. Agents run on this computer, or on a machine you reach over SSH, added in Settings, Machines."}</p>
      </section>
      <section>
        <h2>{"Where are MCP servers?"}</h2>
        <p>{"In Settings, under MCP servers. Add a server once and Noyce gives it to your agents each time they start. See the MCP servers guide."}</p>
      </section>
      <section>
        <h2>{"Errors"}</h2>
        <p>{"Each tab names what failed, such as Could not discover Android devices or Could not load SSH targets, with a Retry button. Most failures mean a tool is missing (adb, Xcode or ssh) or the desktop app is not running."}</p>
      </section>
      <section>
        <h2>Related reading</h2>
        <p><a href="/docs/remote-ssh">Agents on a remote machine over SSH</a> · <a href="/docs/browser-pane">Browser pane</a> · <a href="/docs/mcp-tools">Noyce tools for agents</a> · <a href="/docs/proof">Proof</a> · <a href="/docs/orchestration-and-qa">Orchestration and QA</a></p>
      </section>
    </DocPage>
  );
}
