import DocPage from "../../../components/DocPage";
import { pageMetadata, buildHowToJsonLd } from "../../../lib/seo";

export const metadata = pageMetadata(
  "/docs/quick-actions",
  "Quick Actions and Agent Commands in the Slash Menu | Noyce",
  "Save prompts you use often as quick actions, insert them by typing / in the message box, and reach each agent's own skills and commands there."
);

const howto = buildHowToJsonLd("Add a quick action", "Save a prompt you use often and insert it with /.", [
  { name: "Open Settings", text: "Open Settings and choose Quick actions." },
  { name: "Name it", text: "Under Add a quick action, type a Name such as Review this change." },
  { name: "Write the message", text: "Type the Message the agent should receive." },
  { name: "Save and use it", text: "Select Add quick action. In any chat, type / and pick it from the list." },
]);

export default function Page() {
  return (
    <DocPage
      path="/docs/quick-actions"
      published="2026-12-05"
      title="Quick Actions and Agent Commands in the Slash Menu"
      answer="A quick action is a saved message you insert by typing / in the message box, such as Review the last change for bugs. You manage them in Settings > Quick actions, on the desktop, the website or the phone. The same / menu also lists the selected agent's own skills and commands."
    >
      <script type="application/ld+json" dangerouslySetInnerHTML={{ __html: JSON.stringify(howto).replace(/</g, "\\u003c") }} />
      <section>
        <h2>{"How do I add one?"}</h2>
        <ol>
          <li>{"Open Settings and choose Quick actions."}</li>
          <li>{"Under Add a quick action, type a Name, for example Review this change."}</li>
          <li>{"Type the Message, for example Review the last change for bugs and explain any you find."}</li>
          <li>{"Select Add quick action. Both fields are needed."}</li>
        </ol>
        <p>{"Select Delete next to a quick action to remove it. Quick actions are saved on your desktop, so the same list shows on every device signed in to it."}</p>
      </section>
      <section>
        <h2>{"How do I use one?"}</h2>
        <p>{"In an empty message box, type /. The menu lists Quick actions first, then the agent's Skills and Commands. Keep typing to filter, use the arrow keys to move, and press Enter or Tab to insert. Picking a quick action replaces the / with its message, which you can edit before sending. Press Escape to close the menu."}</p>
        <p>{"With no quick actions saved, the menu says No quick actions yet. Add them in Settings."}</p>
      </section>
      <section>
        <h2>{"Where do Skills and Commands come from?"}</h2>
        <p>{"Noyce reads the selected agent's own skill, command and plugin folders for the chat's project and your user account, and lists what it finds. It reads only names and descriptions and never changes those files. Picking one inserts its slash command for the agent to run. The list depends on the agent, the folder and whether the chat runs in WSL."}</p>
      </section>
      <section>
        <h2>Related reading</h2>
        <p><a href="/docs/composer">The message box</a> · <a href="/docs/settings-reference">Settings reference</a> · <a href="/docs/automations">Automations</a></p>
      </section>
    </DocPage>
  );
}
