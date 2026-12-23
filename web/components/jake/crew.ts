import type { JakeMood } from "../../lib/jake-motion";
import { JAKE_PERSONAS, type JakeOutfit } from "../../lib/jake-outfits";

export type CrewMember = {
  id: Exclude<JakeOutfit, "plain" | "morning">;
  name: string;
  mood: JakeMood;
  /** What the job is called when it floats past him. */
  job: string;
  /** Said over his shoulder when he puts the outfit on. */
  line: string;
  you: string;
  jake: [string, string];
  /** What lands on your lock screen. */
  note: string;
  ask: string;
  /** The button under it on the phone. */
  go: string;
  /** What waits for you, as the app shows it. */
  card?: { title: string; kind: string; icon: "work" | "day"; body: string };
  yes: string;
};

/** One Jake, dressed for the job. */
const JOBS: Omit<CrewMember, "name" | "mood">[] = [
  {
    id: "builder", job: "Checkout is broken", line: "On it.",
    you: "Fix the checkout bug. Leave payments alone.",
    jake: ["On it. Hands off payments.", "It's ready. Have a look first."],
    note: "The checkout fix is ready. Have a look first.",
    ask: "Send the checkout fix to your team?", go: "Send", card: { title: "Checkout works again", kind: "Draft", icon: "work", body: "The last step works again. Payments are exactly as they were." }, yes: "Sent. They have it.",
  },
  {
    id: "detective", job: "Why so slow?", line: "I have a suspect.",
    you: "Why is checkout so slow?",
    jake: ["Let me look. I won't touch anything.", "Found it. The cart asks for every price twice."],
    note: "Found it. The cart asks for every price twice.",
    ask: "Want me to fix it, too?", go: "Fix it", yes: "Good. Consider it solved.",
  },
  {
    id: "reviewer", job: "Check Sam's work", line: "Line 40. We need to talk.",
    you: "Can you check Sam's work?",
    jake: ["Read all of it. It's good, except line 40.", "I wrote Sam a note. Want to see it?"],
    note: "Sam's work is good, except line 40.",
    ask: "Send your note to Sam?", go: "Send", card: { title: "A note about line 40", kind: "Comment", icon: "work", body: "Lovely work, Sam. Line 40 hides an error when the card is declined. Could we show it?" }, yes: "Sent. I was nice about it.",
  },
  {
    id: "night", job: "It broke at 2 AM", line: "Shh. I've got this.",
    you: "If the build breaks tonight, sort it out.",
    jake: ["It broke at 2:14. The fix is ready.", "Go back to sleep. It waits for you."],
    note: "It broke at 2:14. The fix is ready. Go back to sleep.",
    ask: "Send last night's fix?", go: "Send", card: { title: "The build is fixed", kind: "Draft", icon: "work", body: "One test was checking yesterday's date. It checks today's now." }, yes: "Sent. Coffee's on you.",
  },
  {
    id: "secretary", job: "Thursday?", line: "You're free from 11.",
    you: "What does Thursday look like?",
    jake: ["Dentist at 10, the demo at 3.", "You're free from 11 until then. Lunch with Sam?"],
    note: "Dentist at 10. You should leave now.",
    ask: "Add lunch with Sam, Thursday at 12?", go: "Add it", card: { title: "Lunch with Sam", kind: "Thursday, 12:00", icon: "day", body: "The place around the corner. You both need to be back for the demo at 3." }, yes: "It's in your calendar.",
  },
  {
    id: "bouncer", job: "Just send it all", line: "Not without a yes.",
    you: "Just send everything.",
    jake: ["Nice try.", "You get to see it first. Then it goes."],
    note: "Three things want out. Your call.",
    ask: "Let these three out?", go: "Let them out", yes: "They're out. I checked their shoes.",
  },
];

/** On the stage he is between jobs, so those with a busy or a waiting face look around instead. */
export const CREW: CrewMember[] = JOBS.map((it) => {
  const { name, mood } = JAKE_PERSONAS[it.id];
  return { ...it, name, mood: mood === "working" || mood === "waiting" ? "watching" : mood };
});
