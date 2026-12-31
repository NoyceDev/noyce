import { appMetadata } from "../../lib/seo";
import JoinPage from "../../components/JoinPage";
// Only its shell is on the server: who opens it, and what for, stands behind the hash and never gets here.
export const metadata = { ...appMetadata("/join", "See a shared chat", "Somebody who uses Noyce lets you see a chat with a coding agent on their computer."), referrer: "no-referrer" as const };
export default function Page() { return <JoinPage />; }
