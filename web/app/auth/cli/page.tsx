import { appMetadata } from "../../../lib/seo";
import Client from "./Client";
export const metadata = appMetadata("/auth/cli", "Finish signing in", "The code to paste into the terminal where you ran noyce account login.");
export default function Page() { return <Client />; }
