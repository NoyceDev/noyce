import { appMetadata } from "../../lib/seo";
import AppUi from "../../components/AppUi";
export const metadata = appMetadata("/console", "Gnomcode Console", "Your Gnomcode chats, limits and usage, and an encrypted connection to your desktop.");
export default function Page() { return <AppUi />; }
