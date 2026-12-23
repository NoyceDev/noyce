import { pageMetadata } from "../../lib/seo";
import JakeClient from "./JakeClient";

export const metadata = pageMetadata(
  "/jake",
  "Meet Jake, your open-source dev sidekick | Noyce",
  "Touch grass. Jake's got the code. Text him what you need: he puts your coding agents on it, and nothing goes out until you say yes. Free in Noyce.",
);

export default function JakePage() {
  return <JakeClient />;
}
