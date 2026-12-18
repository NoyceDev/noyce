// Answers lead with the direct answer in one or two sentences: people read them, and so do search
// and answer engines that quote them. Keep each one factual and checkable against the product.
// The product name comes from branding.json so a rename is a one-line change.
import branding from "../branding.json";

const NAME = branding.productName;
const CLI = NAME.toLowerCase();

export const landingFaq = [
  { question: `What is ${NAME}?`, answer: `${NAME} is an open source (Apache-2.0) app that runs Claude Code, Codex and Antigravity from one place on your own computer. It shows their chats, limits and usage together, switches between them with a handoff when one runs out, and lets you follow and approve them from your phone over an end-to-end encrypted connection.` },
  { question: "What happens when Claude Code or Codex hits its usage limit?", answer: `${NAME} warns you before the limit runs out and can switch the conversation to another agent. It compiles a short local briefing with the goal, changed files and recent activity, starts the other agent with it, and keeps the original chat. You choose whether it asks first, switches automatically or never switches.` },
  { question: "How do I switch from Claude Code to Codex without losing context?", answer: `Pick the other agent and model in the message box and send. ${NAME} builds the handoff without an AI summarising call, so it costs no extra tokens, and the new agent starts with your goal and the files that changed. The new agent does not inherit the old one's private reasoning.` },
  { question: "Can I control Claude Code, Codex and Antigravity from my phone?", answer: "Yes. Pair the Android app or a phone browser with your desktop to read chats, send instructions and approve or deny what an agent is waiting on. Everything travels through end-to-end encryption, and approvals are never granted automatically." },
  { question: "Is there an Android app?", answer: "Yes. Download the signed APK from the downloads page or the GitHub release. It shows your chats, limits and approvals, sends notifications when an agent needs you, and has home-screen widgets for activity and limits." },
  { question: "Can I run two AI coding agents on the same task and compare them?", answer: "Yes. Choose Compare with another agent on the new chat screen. Both agents get the same request in separate copies of your project, and a comparison screen shows each reply and its changed files. Keep one result to merge it, and the other copy is discarded." },
  { question: "Can I search across all my Claude Code, Codex and Antigravity chats?", answer: `Yes. The sidebar search finds words inside chats from all three agents and shows the matching line. It runs on your own computer, and history from before you installed ${NAME} is included.` },
  { question: `Does ${NAME} send my code or chats anywhere?`, answer: "No. Chats and search stay on your computer and there is no telemetry. Over Remote, your phone and desktop talk through a relay that only carries encrypted data. Publishing usage numbers to your account is optional and never includes chat text." },
  { question: `How much does ${NAME} cost?`, answer: `Nothing. It is open source under the Apache-2.0 license, with no account needed for local use and no subscription of its own. Each agent still runs on your own Claude, ChatGPT or Google plan, which ${NAME} never reads or bills.` },
  { question: `Which operating systems does ${NAME} support?`, answer: `Windows 10 and 11, macOS on Apple Silicon and Intel, Linux on x86_64 and arm64, and Android 8 or later for the phone app. There is also an npm package, installed with npm install -g @noycedev/cli.` },
  { question: `Which agents does ${NAME} support?`, answer: `Claude Code, Codex and Antigravity are fully supported: ${NAME} launches their official command-line tools, including inside WSL on Windows, and reads their own history so existing chats appear automatically. OpenCode, Aider, Goose, Cline and Gemini CLI also run as terminal agents in their own worktrees.` },
  { question: `Does ${NAME} use my agent subscription or API keys?`, answer: `No. ${NAME} starts the official command-line tools, which keep their own sign-in and permissions. It reads their sign-in only if you turn on exact limits or sign-in sync, and never raises an agent's permissions on its own.` },
];
