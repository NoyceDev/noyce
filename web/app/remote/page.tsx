import { appMetadata } from "../../lib/seo";
import AppUi from "../../components/AppUi";
export const metadata = appMetadata("/remote", "Gnomcode Remote", "Pair your phone or browser with Gnomcode to view conversations and send instructions to supported AI coding agents over an encrypted channel.");
export default function RemotePage() { return <AppUi />; }
