import { appMetadata } from "../../lib/seo";
import AppUi from "../../components/AppUi";
export const metadata = appMetadata("/console", "Noyce Console", "Your Noyce chats, limits and usage, and an encrypted connection to your desktop.");
export default function Page() { return <AppUi />; }
