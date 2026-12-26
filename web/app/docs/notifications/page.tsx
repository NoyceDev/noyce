import DocPage from "../../../components/DocPage";
import { pageMetadata, buildHowToJsonLd } from "../../../lib/seo";

export const metadata = pageMetadata(
  "/docs/notifications",
  "Agent Notifications: Approvals, Errors and Limits | Noyce",
  "Choose which agent events Noyce notifies you about, turn on alerts on a phone or browser, and send a test notification."
);

const howto = buildHowToJsonLd("Get Noyce alerts on your phone", "Turn on notifications for a phone or browser signed in to your Noyce account.", [
  { name: "Connect the phone", text: "Sign in on the phone and turn on Use this desktop from your phone on the desktop." },
  { name: "Open Notifications", text: "On the phone, open Settings and choose Notifications." },
  { name: "Turn it on", text: "Turn on Notifications on this device and allow notifications when asked." },
  { name: "Test it", text: "Select Send test to check that alerts arrive." },
]);

export default function Page() {
  return (
    <DocPage
      path="/docs/notifications" updated="2026-12-24"
      published="2026-12-05"
      title="Notifications from Noyce on Desktop and Phone"
      answer="Noyce can notify you when an agent needs approval, hits an error, finishes long work or stops, when a limit runs low, resets or a budget is near, and when Jake has something for you. Choose the events in Settings > Notifications; the same choices apply to the desktop and to every phone or browser that has notifications turned on."
    >
      <script type="application/ld+json" dangerouslySetInnerHTML={{ __html: JSON.stringify(howto).replace(/</g, "\\u003c") }} />
      <section>
        <h2>{"Which events can notify me?"}</h2>
        <p>{"Open Settings > Notifications. Every switch is on by default except Only chats started in Noyce."}</p>
        <ul>
          <li>{"An agent needs your approval: commands and edits the agent asks about."}</li>
          <li>{"An agent hit an error: when it stops and needs you."}</li>
          <li>{"Long work finished: when a turn that took more than 2 minutes is done."}</li>
          <li>{"An agent stopped: when a running chat ends."}</li>
          <li>{"A limit is low or running out: once per limit window."}</li>
          <li>{"A limit reset: when you can use that agent again."}</li>
          <li>{"Budget warnings and limits: when an orchestration or session budget nears or hits its limit."}</li>
          <li>{"Messages from Jake: when you are not looking at his chat. Reminders you asked for always come."}</li>
          <li>{"Only chats started in Noyce: ignore chats you run directly in the agents' own apps. Off by default; limit alerts are not affected."}</li>
        </ul>
        <p>{"You can change these from the desktop, the website or the phone. If a change fails, Noyce says Could not save and which state the switch is still in."}</p>
      </section>
      <section>
        <h2>{"How do I get alerts on my phone or in a browser?"}</h2>
        <ol>
          <li>{"Connect the phone or browser to your desktop. See Remote access."}</li>
          <li>{"On that device, open Settings > Notifications and turn on Notifications on this device. Allow notifications when the browser or phone asks."}</li>
          <li>{"Select Send test to check that alerts reach the device."}</li>
        </ol>
        <p>{"If you blocked notifications, Noyce says Notifications were not allowed. Allow them in your browser or phone settings. If the browser cannot show notifications at all, install the Android app or use another browser."}</p>
      </section>
      <section>
        <h2>{"What is in a notification?"}</h2>
        <p>{"The name of the chat and the start of what the agent said, or which limit reset. Jake writes in his own words, with his picture; on a phone that does not have his key yet, or in an Android app older than 2.6.0, his notification only says that there is a message. Tap one to open that chat, where you can answer an approval with Allow or Deny. Noyce never answers an approval for you."}</p>
      </section>
      <section>
        <h2>{"Who can read it?"}</h2>
        <p>{"For your phone or browser, the name of the chat and what was said are encrypted on your computer, for that device alone. The notification service in between sees the kind of event and which agent, not what was said. A device that has not been set up for this yet gets a general sentence instead."}</p>
        <p>{"Tapping a notification opens its chat on the computer it is on, also when another one is selected. The message is there at once, before your phone has reached the computer; when it is long, the rest follows. If the computer is off, you see what is saved on your phone and that it does not answer."}</p>
      </section>
      <section>
        <h2>{"Quiet hours"}</h2>
        <p>{"Turn on Quiet hours and set From and Until. In that time only reminders you asked for come through. What Jake said meanwhile comes when they end."}</p>
      </section>
      <section>
        <h2>{"Stay connected on Android"}</h2>
        <p>{"In the Android app, Stay connected keeps the link to your computer While agents work, or Always, with a small silent notification that says who is working and who needs you. It is off until you turn it on. See Android app."}</p>
      </section>
      <section>
        <h2>{"The Activity count"}</h2>
        <p>{"Inside Noyce, the number on the Activity button in the title bar counts chats that are waiting for you and sessions that stopped with an error. It clears itself once they are dealt with, wherever you answer, and dismissing a row in Activity removes it from the count until that chat needs you again. See Arrange the Workspace for the Activity feed."}</p>
      </section>
      <section>
        <h2>{"The limit warning"}</h2>
        <p>{"Settings > General has Warn 30 minutes before, under When a limit runs out. It is the same setting as A limit is low or running out."}</p>
      </section>
      <section>
        <h2>{"Slack"}</h2>
        <p>{"Noyce can also post agent events to a Slack channel. Set it up in Settings > Slack; the Slack integration guide covers it."}</p>
      </section>
      <section>
        <h2>Related reading</h2>
        <p><a href="/docs/approve-from-phone">Approve from your phone</a> · <a href="/docs/android-app">Android app</a> · <a href="/docs/jake">Jake</a> · <a href="/docs/remote-access">Remote access</a> · <a href="/docs/slack-integration">Slack integration</a> · <a href="/docs/workspace-layout">Arrange the Workspace</a></p>
      </section>
    </DocPage>
  );
}
