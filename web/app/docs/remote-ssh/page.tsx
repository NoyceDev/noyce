import DocPage from "../../../components/DocPage";
import { pageMetadata } from "../../../lib/seo";

export const metadata = pageMetadata(
  "/docs/remote-ssh",
  "Run Agents on a Remote Machine over SSH | Noyce",
  "Start Claude Code, Codex or another agent CLI on a machine you reach over SSH, keep it running in tmux, and review its changes in Noyce."
);

export default function Page() {
  return (
    <DocPage
      path="/docs/remote-ssh"
      published="2026-12-05"
      title="Run Agents on a Remote Machine over SSH"
      answer="Noyce can start an agent on another machine you reach over SSH. The agent runs in the project folder on that machine, inside tmux when the machine has it, so closing Noyce or losing the network does not stop it. You talk to it in its terminal in the chat, and Changes, Git, Files and the workspace terminal all work on that machine."
    >
      <section>
        <h2>{"What do I need?"}</h2>
        <ul>
          <li>{"The ssh command on this computer, and a key that signs you in to the machine without a password prompt. Noyce uses your own SSH config, keys and ssh-agent. It never asks for or stores a password."}</li>
          <li>{"The machine's host key already in your known_hosts. Noyce never accepts an unknown host key for you."}</li>
          <li>{"The agent CLI installed on the machine and on the PATH of a login shell there (Noyce runs every command through sh -lc, so ~/.profile counts)."}</li>
          <li>{"A login shell on the machine that is sh, bash, zsh, dash, ksh or fish. tcsh, csh and nushell are not supported."}</li>
          <li>{"tmux on the machine, so the agent keeps running when the connection drops. Without it you can still start an agent, but it stops when the connection closes."}</li>
          <li>{"git on the machine for the Changes list and for worktrees."}</li>
        </ul>
      </section>
      <section id="first-time">
        <h2>{"Never used SSH before? Set it up in five steps"}</h2>
        <p>{"You need three things from whoever runs the machine (or from your cloud provider's dashboard): its address, such as 203.0.113.10 or box.example.com, your user name on it, and a way to sign in once, usually a password or a key file they gave you. Run the commands below in PowerShell on Windows or in Terminal on macOS and Linux. Replace user and host with your own."}</p>
        <ol>
          <li>{"Make a key on this computer. Press Enter at every question to accept the defaults (a passphrase is optional)."}<pre tabIndex={0}><code>{"ssh-keygen -t ed25519"}</code></pre>{"This creates two files in the .ssh folder in your home folder: id_ed25519 is private and never leaves this computer, id_ed25519.pub is the public half you give to machines."}</li>
          <li>{"Put the public key on the machine. On macOS and Linux:"}<pre tabIndex={0}><code>{"ssh-copy-id user@host"}</code></pre>{"On Windows, in PowerShell:"}<pre tabIndex={0}><code>{'type $env:USERPROFILE\\.ssh\\id_ed25519.pub | ssh user@host "mkdir -p ~/.ssh && chmod 700 ~/.ssh && cat >> ~/.ssh/authorized_keys && chmod 600 ~/.ssh/authorized_keys"'}</code></pre>{"Both ask for your password on the machine one last time. On a cloud server you can instead paste the contents of id_ed25519.pub into the provider's SSH keys page when you create the server."}</li>
          <li>{"Sign in once by hand, so this computer learns the machine's fingerprint. Answer yes when ssh asks whether to continue connecting. It should now sign you in without a password. Type exit to leave."}<pre tabIndex={0}><code>{"ssh user@host"}</code></pre></li>
          <li>{"Optional: give the machine a short name. Add these lines to the file named config in the same .ssh folder (create it if it is not there), then ssh mybox works on its own and you can type mybox as the Host in Noyce. If your provider gave you a key file instead, point IdentityFile at that file."}<pre tabIndex={0}><code>{"Host mybox\n  HostName 203.0.113.10\n  User ubuntu\n  IdentityFile ~/.ssh/id_ed25519"}</code></pre></li>
          <li>{"In Noyce, open Settings and choose Machines. Under Add a machine, fill in Host (the address or the short name), User, and the Project folder on the machine, then select Add and test. When the card says Online you can pick the machine under Runs on in the folder chip of a new chat."}</li>
        </ol>
        <p>{"If ssh user@host in step 3 still asks for a password, the key did not get copied: repeat step 2. If Noyce says an agent is not found, install that agent on the machine and sign in to it there, then press Test."}</p>
      </section>
      <section>
        <h2>{"Add a machine"}</h2>
        <ol>
          <li>{"Open Settings and choose Machines, or select Manage machine in a chat's Overview."}</li>
          <li>{"Under Add a machine, fill in Host (a name from your SSH config works), User and Port if your config does not set them, and the Project folder on that machine. Select Add and test."}</li>
          <li>{"The card shows the status in words (Online, Offline or Not tested) with the time of the last test, and the Agents, tmux and Folder it found. Press Test again any time to look again. Edit changes the address or folder, or gives the machine a name; Remove forgets it without deleting anything on it."}</li>
          <li>{"Under Agents the card lists each agent on that machine as Ready, Sign-in required, Installed, sign-in not checked, or Not installed. An agent that needs installing or signing in shows the command to run there."}</li>
        </ol>
      </section>
      <section id="phone">
        <h2>{"Use an SSH machine from your phone"}</h2>
        <p>{"Your phone reaches an SSH machine through Noyce on this computer: the phone talks to this computer over Remote, and this computer talks to the machine over SSH. When this computer is off, asleep or offline, the phone cannot reach the machine, although an agent running there in tmux keeps working."}</p>
        <p>{"To use the machine from your phone with this computer off, select Always on from your phone on the machine's card in Settings, Machines. After one confirmation listing each step, Noyce installs the matching version verified against release checksums, sets up a background service (systemd with linger on Linux, launchd on macOS, a scheduled task on Windows, or tmux fallback), signs the machine in with a one-time code (never copying this computer's session token), and enrolls it for Remote on 127.0.0.1 only. You can also set it up by hand with npm install -g @noycedev/cli, noyce daemon --headless, noyce account login, and noyce host enroll --confirm."}</p>
        <p><a href="/docs/always-on-agents-from-phone">{"Reach your agents from your phone with your computer off"}</a>{" walks through it, including a service that survives reboots."}</p>
      </section>
      <section id="terminal">
        <h2>{"Open a terminal, install and sign in"}</h2>
        <p>{"Terminal on the machine's card opens a full shell on that machine, starting in its project folder. Hide terminal keeps it running so you can come back to it; End shell closes it."}</p>
        <p>{"Next to an install or sign-in command, Run in terminal opens that terminal and types the command for you. Finish any browser step or prompt the agent shows, then press Test. Agent sign-ins are kept per machine: sign in once on each machine, or turn on sign-in sync below so Noyce copies them for you."}</p>
      </section>
      <section id="sign-in-sync">
        <h2>{"Keep sign-ins the same on your machines"}</h2>
        <p>{"Sign-in sync, under Settings > Machines, is off until you turn it on. Pick the agents (Claude Code, Codex, OpenCode) whose sign-ins it keeps the same. Turning it on is your request for Noyce to write those agents' sign-in files; the first file it replaces is kept beside it with .noyce-backup added to its name, and later writes leave that copy alone."}</p>
        <ul>
          <li>{"SSH machines: turn on each machine under SSH machines. This computer writes its sign-in there over SSH, and when an agent on that machine renews it, the new one comes back here, but only when it is for the same account. Codex says which account a sign-in is for in its sign-in file, and Claude Code says which account and which organization pays for it in its .claude.json, so a renewal for the same account comes back and one for another account or organization is left there, and Settings says so. Claude Code rewrites .claude.json only when someone signs in, so after Noyce writes this computer's sign-in to a machine whose .claude.json names another account, a renewal there counts as this computer's until that file changes. Taking it back matters: a renewal there can retire the refresh token this computer holds too. OpenCode's sign-in file does not say which account it is for, so Noyce never takes it back. If Noyce cannot read which account it is for, because the machine stopped answering or a file cannot be opened, it takes nothing back and writes nothing there that time, and tries again at the next sync. A sign-in left there stays until this computer's sign-in renews, which then goes there, or until you turn the machine off and on to send it now. If you later change a machine's address (host, user or port), Noyce stops syncing with it and asks you to turn it on again, so a sign-in never goes to or comes from a machine you did not pick."}</li>
          <li>{"WSL distros (Windows): each running distro that holds one of your projects or has an agent installed is listed under WSL distros. Turn it on there and it syncs the same way as an SSH machine, through WSL instead of SSH, with the same same-account rule. Noyce never starts a stopped distro for this; it syncs again when the distro next runs."}</li>
          <li>{"Other computers and VMs that run Noyce: turn sign-in sync on in each one too (on a VM or server without a screen, from your phone or the website under Settings > Account while connected to it). Each shows its own code under This machine's code (on a machine without a screen, run noyce sign-in-code there) and lists the others under Noyce hosts. To approve a host, type the code that host shows as its own into the field next to it; paste, spaces and dashes are fine. Noyce approves it only when all 20 characters match, and says so next to the field when they do not. Each host shows when it joined, and hosts with the same name are marked, so check the code on the machine itself. Approve this machine there the same way. Sign-ins then travel through your Noyce account end-to-end encrypted: the account keeps only ciphertext and a version number, and only the hosts you approved can open it."}</li>
          <li>{"A renewed sign-in reaches the other hosts within about two minutes. When two hosts renew at the same moment, the first to reach the account wins and the other takes it. Some providers allow one live copy of a sign-in, so using it on two machines at once can still sign one out. Restart running chats of that agent to use a new sign-in."}</li>
          <li>{"Signing out of an agent on one machine leaves it signed out there; Noyce does not sign it back in. Stop syncing on a host to stop sending to it and taking from it. Turn sync off on that host, or remove the computer under Devices, to revoke it everywhere: its copies are deleted from the account and it has to be approved again."}</li>
          <li>{"Not synced: Claude Code on a Mac (it keeps its sign-in in the Keychain; use a long-lived token from claude setup-token under Settings > Agents instead), Antigravity (it keeps its sign-in in the system keyring; sign in on each machine with agy login), and Codex where it is set to keep its sign-in in the keyring. Settings says which."}</li>
        </ul>
      </section>
      <section>
        <h2>{"Start an agent there"}</h2>
        <ol>
          <li>{"On the new chat screen, open the folder chip above the box and pick the machine under Runs on. Machines whose last Test did not pass, or found no agent, stay listed with their status and the reason a chat cannot start there."}</li>
          <li>{"Choose the folder. The folder list shows the folders on that machine where you already had a chat, newest first; with none chosen, the chat starts in the machine's project folder. When your most recent project is on a machine, a new chat already has that machine and folder picked. If the machine was removed or cannot take a chat now, the new chat starts on This computer and asks for a folder. When you started the new chat in a project on that machine, it stays there instead, says why above the box, and sends nothing until you choose another place."}</li>
          <li>{"Pick the agent. Agents the Test did not find on that machine are marked Not found on it; other agent CLIs it found are listed under Also found on, followed by the machine name."}</li>
          <li>{"Turn on Isolate in worktree under Options, next to Send, to give the agent its own git worktree on that machine, then send your first message."}</li>
        </ol>
        <p>{"Noyce opens ssh -t to the machine, changes to the project folder and starts the agent in a tmux session named noyce-ssh- followed by the chat id. The chat shows the agent terminal and a bar that says where it runs and whether it is connected. Its name says where it runs, such as Codex on build-box."}</p>
        <p>{"The first time Codex opens a folder on a machine it asks its own question about trusting that folder. Answer it in the chat's terminal."}</p>
        <p>{"On the Tasks page, Runs on works the same way: pick the machine to start a chat for an issue there, with that machine's agents."}</p>
      </section>
      <section id="repository">
        <h2>{"Start from a repository on the machine"}</h2>
        <p>{"With a machine picked under Runs on, choose Start from a repository... in the folder chip, then pick a GitHub, GitLab or Bitbucket repository or paste a clone address. Noyce clones it on the machine into ~/noyce/repos/ followed by the host, owner and name, or updates the copy already there, and starts the chat in it."}</p>
        <p>{"Your GitHub, GitLab or Bitbucket sign-in on this computer is used for that clone only and is never saved on the machine. Pushing from the machine later uses the machine's own git sign-in, so set that up there if you want to push."}</p>
      </section>
      <section>
        <h2>{"Which agents work?"}</h2>
        <ul>
          <li>{"Claude Code (claude): the model and your first message are passed on the command line. Resume after End runs claude --continue in the same folder."}</li>
          <li>{"Codex (codex): the model and your first message are passed on the command line. Resume after End runs codex resume --last in the same folder."}</li>
          <li>{"Antigravity (agy) and OpenCode (opencode): the model is passed with --model and your first message is typed into the agent once it has started. Neither can reopen a conversation without an id Noyce cannot read on the machine, so there is no Resume."}</li>
          <li>{"Aider, Goose, Cline and Gemini CLI: started with no extra arguments, and your first message is typed in once they start. No Resume."}</li>
        </ul>
        <p>{"Resume reopens the most recent conversation in that folder. With a worktree per chat that is always this chat's conversation; without one, another chat in the same folder may have been more recent."}</p>
      </section>
      <section>
        <h2>{"Connection drops, Detach and Reattach"}</h2>
        <p>{"When the connection drops, the bar says Reconnecting and Noyce tries again, waiting longer between tries, for up to 30 minutes. If the tmux session is still there it reattaches and the terminal picks up where it was. Detach closes the connection on purpose and leaves the agent running. Reattach connects again. End agent stops the agent and closes its tmux session; files and worktrees stay on the machine."}</p>
        <p>{"After Noyce restarts, open the chat and it reconnects on its own. The machine's card in Settings, Machines also lists Running agents, the tmux sessions Noyce started there, with Reattach and End."}</p>
      </section>
      <section>
        <h2>{"Changes, Git and Files"}</h2>
        <p>{"The Changes list reads git status and diffs on the machine over SSH, including new files, against the commit the worktree started from. The Git pane works the same as for a local chat: stage or discard a hunk or a line, commit, write the message with an agent, pull, amend, push and force push with lease, and continue or abort a merge with conflicts. git runs on the machine, so its hooks run there too and their output shows in the pane."}</p>
        <p>{"Files browses, opens and saves files in the chat folder on the machine. If the file changed there since you opened it, Save stops and asks before it overwrites. The workspace terminal opens a shell in the chat folder on the machine, inside tmux when it has it, so the shell keeps running when you close the pane."}</p>
        <p>{"Short commands share one SSH connection per machine for a minute, so the panes stay quick. On Windows each command opens its own connection."}</p>
        <h2>{"Pull requests, merge and conflicts"}</h2>
        <p>{"The PR tab, the Overview PR row and Open a pull request read the branch and the origin remote on the machine, push from there, and call GitHub from this computer with your own gh sign-in, so gh needs to be signed in here, not on the machine. GitLab and Bitbucket use the tokens saved in Noyce."}</p>
        <p>{"For a chat with a worktree, Actions can merge it into the branch it was cut from, discard it, or open a pull request, all on the machine. Merge waits until the agent has ended. Merge conflicts are predicted against that branch on the machine and shown in the Overview."}</p>
        <h2>{"Workers"}</h2>
        <p>{"Workers of a remote chat start on the same machine, each in its own worktree cut from the machine's project folder, with the agents found there. Their check command runs on the machine, in the worker's worktree."}</p>
        <h2>{"Attached files and Compare"}</h2>
        <p>{"Files you attach are copied to ~/.noyce/attachments on the machine, and the message lists their paths there. With Compare on, both agents start on the same machine, each in its own worktree."}</p>
      </section>
      <section>
        <h2>{"Worktrees on the machine"}</h2>
        <p>{"A worktree is created under ~/.noyce/worktrees/checkouts on the machine, on a branch named noyce/ followed by the chat id, starting from the folder's current commit. The machine's card lists its worktrees. Remove deletes a Noyce worktree folder and keeps its branch, so committed work stays; if it has uncommitted changes Noyce asks first. A worktree whose chat is still connected cannot be removed."}</p>
      </section>
      <section>
        <h2>{"When something fails"}</h2>
        <ul>
          <li>{"Host key unknown: Noyce shows the ssh command to run in a terminal yourself. Check the fingerprint, answer yes, then press Test."}</li>
          <li>{"Host key changed: the key on record no longer matches. Confirm with whoever runs the machine before removing the old entry with ssh-keygen -R."}</li>
          <li>{"Sign-in refused: add your public key to ~/.ssh/authorized_keys on the machine (for example with ssh-copy-id), or load your key into ssh-agent."}</li>
          <li>{"Cannot reach the machine: check the host name, the port and your network or VPN."}</li>
          <li>{"Agent not found: the message names the install command for that agent. Install it on the machine, then press Test."}</li>
          <li>{"tmux not found: Noyce asks whether to start without it, and says the agent will stop when the connection closes."}</li>
          <li>{"First message too long: Claude Code and Codex take it on the command line, which tmux and Windows limit. Shorten it, start the chat, then send the rest in the agent terminal."}</li>
        </ul>
      </section>
      <section>
        <h2>{"Limits in this version"}</h2>
        <p>{"Archive and Recover worktree, Open in IDE, diagnostics and the browser preview work with folders on this computer, so they are hidden for a remote chat. Usage limits shown in Noyce are for agents on this computer. Scheduled tasks can run on a machine (see Automations); bots run on this computer or in WSL. For Claude Code and Codex your first message is passed as a command argument, so other users on that machine could see it in the process list while the agent runs."}</p>
      </section>
      <section>
        <h2>Related reading</h2>
        <p><a href="/docs/devices-and-targets">Devices and targets</a> · <a href="/docs/worktrees">Worktrees</a> · <a href="/docs/terminals">Terminals</a> · <a href="/docs/tasks">Tasks</a> · <a href="/docs/supported-agents">Supported agents</a></p>
      </section>
    </DocPage>
  );
}
