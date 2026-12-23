import { JAKE_PERSONAS } from "../../lib/jake-outfits";
import JakeMascot from "./JakeMascot";

const EVERYONE = ["builder", "secretary", "detective", "night", "plain", "reviewer", "morning", "bouncer"] as const;

/** The whole wardrobe, shoulder to shoulder. */
export default function JakeEveryone() {
  return <div className="jk-end-crew">{EVERYONE.map((outfit) => {
    const { mood } = JAKE_PERSONAS[outfit];
    return <JakeMascot key={outfit} outfit={outfit} mood={mood === "working" || mood === "waiting" ? "watching" : mood} decorative />;
  })}</div>;
}
