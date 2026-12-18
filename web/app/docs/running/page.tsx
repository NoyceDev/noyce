import DocPage from "../../../components/DocPage";
import { pageMetadata } from "../../../lib/seo";
export const metadata = pageMetadata("/docs/running", "See an Agent's Background Tasks, Processes and Ports | Noyce", "The Running view lists an agent's background tasks, the processes it started and the ports they listen on, per chat.");
export default function Page() { return <DocPage path="/docs/running" published="2026-12-07" title={"Running: background tasks, processes and ports"} answer={"The Running view on Home and in each chat shows what an agent left running: its background tasks, the processes it started and the ports they listen on. It is read only."}>
<section><h2>{"Where does the information come from?"}</h2><ul><li>{"Background tasks come from the agent's own job events. Claude Code reports background jobs; for agents that report none, Noyce shows unknown instead of guessing."}</li><li>{"Processes and ports are matched to a chat by which process started them, on Windows, macOS and Linux. Noyce does not read command lines or environment variables. Inside WSL it shows unknown."}</li></ul></section>
<section><h2>{"Which agents?"}</h2><p>{"Every agent. Processes and ports work for any agent Noyce starts; background tasks need an agent that reports them."}</p></section>
<section><h2>Related reading</h2><p><a href="/docs/terminals">Terminals</a> · <a href="/docs/browser-pane">Browser pane</a> · <a href="/docs/worktrees">Worktrees</a></p></section>
</DocPage>; }
