import DocPage from "../../../components/DocPage";
import { pageMetadata } from "../../../lib/seo";
export const metadata = pageMetadata("/docs/effort-and-compact", "Thinking effort and compact context | Noyce", "Choose Claude Code's thinking effort per chat and compact a long conversation from the Noyce message box.");
export default function Page() { return <DocPage path="/docs/effort-and-compact" published="2026-12-07" title={"Thinking effort and compact context"} answer={"In a Claude Code chat you can choose how hard the model thinks, from the levels Claude Code reports for that model. A Compact button asks the agent to shorten its context, for agents that have a compact command."}>
<section><h2>{"Thinking effort"}</h2><p>{"Only the levels the chosen model supports are shown. Noyce passes the level when it starts or resumes Claude Code, so your own Claude settings are not changed. Codex keeps its own reasoning setting, and Antigravity's effort is part of its model names."}</p></section>
<section><h2>{"Compact context"}</h2><p>{"Shown for Claude Code, Codex, Antigravity and OpenCode chats that Noyce runs. Noyce asks you to confirm, keeps your draft and the chat history, and links to the agent terminal where the result appears. It is disabled while the agent is working or waiting for an approval. On a phone the controls are icons."}</p></section>
<section><h2>{"Why is there no context meter?"}</h2><p>{"Noyce does not yet have a reading of how full the context is that it can trust, so it shows none rather than a guess."}</p></section>
<section><h2>Related reading</h2><p><a href="/docs/slash-commands">Slash commands</a> · <a href="/docs/composer">Composer</a> · <a href="/docs/model-switching">Model switching</a></p></section>
</DocPage>; }
