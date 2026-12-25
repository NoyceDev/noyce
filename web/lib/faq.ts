export const faqGroups = [
  {
    "title": "Getting started",
    "questions": [
      {
        "question": "Do I need a Noyce account?",
        "answer": "No account is needed for local features. Optional account metadata sync and Remote discovery use a Noyce account; your agents keep separate vendor accounts."
      },
      {
        "question": "Is Noyce open source?",
        "answer": "Yes. Noyce is open source under the Apache-2.0 license, with no Noyce account or telemetry required. You still use your own Claude Code, Codex or Antigravity subscription or API access."
      },
      {
        "question": "Does Noyce work offline?",
        "answer": "Local reporting, inspection and orchestration do not require Noyce cloud services. Official agent inference may still require the vendor network; disable update checks and leave optional services off to avoid Noyce network traffic."
      },
      {
        "question": "Which operating systems are supported?",
        "answer": "Windows (x64 and ARM64, each as an installer and ZIP; the ARM64 app runs natively), macOS (Apple Silicon and Intel, as a .dmg or ZIP) and Linux (x86_64, arm64 and x86_64 musl archives, plus a .deb and desktop ZIP for x64), and Android 8 or later for the phone app. The CLI also installs on Windows, macOS and Linux with npm install -g @noycedev/cli. On Windows, Noyce also discovers sessions inside WSL distros and can launch agents there."
      },
      {
        "question": "macOS says Noyce is damaged, or Windows says it protected my PC. What do I do?",
        "answer": "Noyce's installers are not signed by Apple or Microsoft yet, so the first launch warns. Check the download against the published SHA-256 checksum, then allow it once: on macOS, click Open Anyway in System Settings > Privacy & Security, or run xattr -dr com.apple.quarantine /Applications/Noyce.app; on Windows, click More info, then Run anyway. The Open Noyce the first time guide has every step."
      },
      {
        "question": "How do I update Noyce?",
        "answer": "On Windows, Noyce checks for updates unless you turn checks off, and installs only an installer whose Ed25519 signature matches the key built into your copy. You can also run the latest installer or the PowerShell install command again. On macOS and Linux, run the install script again or download the new archive. With npm, run npm install -g @noycedev/cli@latest. Your sessions and settings are kept."
      },
      {
        "question": "How do I uninstall Noyce?",
        "answer": "On Windows, open Settings, Installed apps, and uninstall Noyce; the uninstaller removes the app, its shortcuts, the sign-in entry and the PATH entry it added, and keeps files it did not create. For an npm install, run npm uninstall -g @noycedev/cli. Run noyce uninstall first to remove Noyce's Claude Code hooks; the Uninstall guide covers every platform. Local history stays in your Noyce data folder until you delete it."
      },
      {
        "question": "Do I install agent CLIs separately?",
        "answer": "Yes. Install and authenticate the official CLI you want to launch, then let Noyce discover it on PATH. Noyce does not supply provider subscriptions or credentials."
      }
    ]
  },
  {
    "title": "Supported agents",
    "questions": [
      {
        "question": "Which agents does Noyce observe?",
        "answer": "Claude Code, Codex and Antigravity are built in, with structured chat, history and limits. Other coding CLIs can run as terminal agents. Available token, model and quota fields vary by source."
      },
      {
        "question": "Does Noyce support Gemini CLI, Cursor, Aider, Cline or Teams?",
        "answer": "Gemini CLI, Aider and Cline run as terminal agents: they start in their own worktree with a raw terminal, but have no structured usage, limits, resume or handoff. They show as presets when installed. Cursor is not an agent integration, though Noyce can open files in Cursor as an editor. There is no Teams product. Antigravity uses Google's Gemini models and has full support."
      },
      {
        "question": "Will more agents be added?",
        "answer": "New support needs a documented source contract, anonymized fixtures and capability tests. No future agent or release date is promised by the current support list."
      }
    ]
  },
  {
    "title": "Model switching",
    "questions": [
      {
        "question": "What is a zero-token handoff?",
        "answer": "Noyce builds what the next agent receives on your computer, without calling a model. The next agent still reads it, which uses its input tokens."
      },
      {
        "question": "Does the new agent receive my full history?",
        "answer": "Up to about 32,000 characters, yes. A longer chat goes as a brief of what is open, decided, changed and failing, plus the latest conversation; you can edit it first. The original chat stays as it was, and the old agent's private reasoning is not carried over."
      },
      {
        "question": "What happens to the old session?",
        "answer": "Its history is preserved while the handoff creates a fresh target session. Inspect lifecycle state before allowing both agents to edit the same workspace."
      },
      {
        "question": "Can I switch back?",
        "answer": "You can select an eligible supported target again or return to the original history. A fresh handoff does not merge provider-internal sessions or guarantee native resume across every CLI."
      }
    ]
  },
  {
    "title": "Jake",
    "questions": [
      {
        "question": "Who is Jake?",
        "answer": "The assistant in Noyce. You text him in plain words and he gets it done with the coding agents you already have: work on a ticket, a review, a question, a reminder, a list. He uses one of your own agents to think, so there is no extra subscription, and it counts against that agent's limits."
      },
      {
        "question": "Does Jake do things without asking?",
        "answer": "He asks before he pushes, merges, deletes, comments or sends. You can allow single kinds of action; mail always asks. He starts tickets on his own only when they match a rule you set, and he does nothing with tickets until you turn that on."
      },
      {
        "question": "Does Jake work while my computer is off?",
        "answer": "One of your computers has to be on. If you are signed in and a second computer can read him, the next one goes on when the first is off. With every computer off, your phone still shows him and what you write waits."
      }
    ]
  },
  {
    "title": "Remote access",
    "questions": [
      {
        "question": "How do I pair my phone?",
        "answer": "Confirm account access when linking the native app. Every device signed in to that account can then open its available sessions automatically. No phone pairing or per-desktop approval is required."
      },
      {
        "question": "Has Remote had an outside security review?",
        "answer": "Not yet. Its encryption is covered by automated tests against the real relay, and the code is open, but nobody outside the project has reviewed it."
      },
      {
        "question": "What can I do from my phone?",
        "answer": "Read chat history, launch supported CLIs, choose a workspace, send prompts, interrupt a turn, browse changes, files and artifacts, and attach files up to 15 MiB. Open the agent terminal for live output, retained history, keyboard input and login links. Imported history stays read-only until you choose Continue here. Provider login flows that require a desktop localhost callback may still need the desktop browser."
      },
      {
        "question": "Can I approve permission prompts from my phone?",
        "answer": "Yes, for all three agents. Claude Code: the optional hook from noyce integrate claude forwards a one-line summary of the prompt. Codex and Antigravity: turn on protocol mode first with noyce protocol-approvals enable codex (or antigravity); it is off by default and applies to new launches. Timeouts and errors leave the decision to the agent's own dialog, and nothing is ever allowed by default."
      },
      {
        "question": "What can I not do remotely?",
        "answer": "Raise an agent's permissions, get around its approval prompts, or type into a terminal the phone did not open. Your computer also has to be on and online."
      },
      {
        "question": "Does pairing survive a reload?",
        "answer": "Native consent survives updates and reloads; a phone or browser that has not connected for 90 days loses its access. Devices can disable a native app for all signed-in devices. Native sign-out clears its consent; browser sign-out clears local connection credentials."
      }
    ]
  },
  {
    "title": "Cost and privacy",
    "questions": [
      {
        "question": "What do usage costs represent?",
        "answer": "Usage costs are estimated API-equivalent amounts, not a bill. Your agent provider determines its own subscription or usage charges."
      },
      {
        "question": "Does Noyce read my agent API keys?",
        "answer": "It does not read official agent subscription tokens for launch or model discovery. Exact limits, when you turn them on, read the agent's own sign-in to ask the provider for your limits, and sign-in sync, when you turn it on, copies the sign-ins you pick between your machines. Optional Noyce account authentication uses its own separate credentials; avoid typing secrets into conversations because redaction is not perfect."
      },
      {
        "question": "What data leaves my machine?",
        "answer": "Optional account sync sends a non-E2EE metadata snapshot, currently including labels and automation metadata. Paired Remote deliberately carries conversation and commands as ciphertext to your trusted device; chat events are excluded from metadata sync. Signed in, Jake is also kept in your account as ciphertext only your devices can read; files and unfinished code go only from device to device."
      },
      {
        "question": "Can I delete local history?",
        "answer": "Session deletion removes Noyce chat rows without modifying agent logs. A complete store reset requires stopping Noyce and handling state.db, sidecars and backups; preserved agent logs can be ingested again."
      }
    ]
  },
  {
    "title": "Troubleshooting",
    "questions": [
      {
        "question": "Why does Claude Code keep logging me out?",
        "answer": "Claude Code processes that share one sign-in each refresh it, and a refresh token works only once, so when several refresh together the others are logged out. Noyce often runs many Claude processes at once. To avoid this, run claude setup-token in a terminal and paste the token in Settings > Agents under Long-lived Claude token. That token never refreshes, and Noyce gives it only to the Claude Code processes it starts."
      },
      {
        "question": "Why is my agent not detected?",
        "answer": "Start the official agent and run noyce doctor. Check its supported log location, home overrides and PATH, then restart Noyce after a CLI installation."
      },
      {
        "question": "Why is my quota unknown?",
        "answer": "Not every agent records a reliable quota window. Noyce leaves missing data unknown; inspect your official CLI or provider usage page rather than treating unknown as zero."
      },
      {
        "question": "Why will my phone not connect?",
        "answer": "Check that the computer is on, that Noyce is running on it, and that both use the same account. Use this desktop from your phone has to be on in Settings, Devices and phone. Tap the pill on the phone for the reason and Try again."
      }
    ]
  }
];
