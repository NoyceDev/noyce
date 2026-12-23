// Answers lead with the direct answer in one or two sentences: people read them, and so do search
// and answer engines that quote them. Keep each one factual and checkable against the product.
// The product name comes from branding.json so a rename is a one-line change.
import branding from "../branding.json";

const NAME = branding.productName;

// Only what the page has not already answered. The rest is in /docs/faq.
export const landingFaq = [
  { question: "What does it cost?", answer: `Nothing. ${NAME} is open source, and you don't need an account to use it on your computer. You only pay for the Claude, ChatGPT or Google plans you already have.` },
  { question: "Do I need API keys?", answer: `No. ${NAME} runs the official Claude Code, Codex and Antigravity apps with the sign-ins you already use.` },
  { question: "What does the next agent know when I switch?", answer: "Your goal, the files that changed and what happened recently. The original chat stays where it is. The one thing it doesn't get is the first agent's private reasoning." },
  { question: "Does my computer have to stay on?", answer: "Yes, to carry on from your phone. The agents run on your computer, and your phone is the way in. You can also run them on another machine that's always on." },
  { question: "Which agents work with it?", answer: "Claude Code, Codex and Antigravity get everything, including the chats you had before. OpenCode, Aider, Goose, Cline, Gemini CLI and other coding agents run in a terminal inside the app." },
];
