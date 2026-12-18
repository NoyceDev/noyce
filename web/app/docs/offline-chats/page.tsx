import DocPage from "../../../components/DocPage";
import { pageMetadata } from "../../../lib/seo";
export const metadata = pageMetadata("/docs/offline-chats", "Read chats on your phone while the desktop is off | Noyce", "The Noyce phone app and website keep an encrypted copy of your last 30 chats so you can read them when your computer is off.");
export default function Page() { return <DocPage path="/docs/offline-chats" published="2026-12-07" title={"Offline chats on your phone"} answer={"The phone app and the website keep an encrypted copy of your 30 most recent chats on the device, so you can still read them while your computer is off or offline. Sending a message still needs the desktop."}>
<section><h2>{"How is it stored?"}</h2><p>{"In the browser's storage on that device, encrypted with AES-GCM under a key the page cannot export. It is on by default. Settings > Security > Offline chats has the switch, how much space it uses and Clear saved chats. Signing out clears it."}</p></section>
<section><h2>{"What is not saved?"}</h2><p>{"Older messages and attachments that were never loaded on the phone. They say the desktop is needed, and open again once it is back."}</p></section>
<section><h2>Related reading</h2><p><a href="/docs/remote-access">Remote access</a> · <a href="/docs/android-app">Android app</a> · <a href="/docs/privacy">Privacy</a></p></section>
</DocPage>; }
