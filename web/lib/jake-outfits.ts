// Jake's personas: what he wears, and when. Drawn in the same flat shapes and the same 300 x 280 box as Jake himself.
//
// Built to be shared. The site uses it through lib/jake-motion.ts:
//   const jake = mountJake(box, { outfit: "builder", mood: "working" });
//   jake.setOutfit("reviewer");   // he turns round once and is dressed
//   jake.setMood("suspicious");
// JAKE_PERSONAS says which persona fits which kind of work.

import type { JakeMood } from "./jake-motion";

export type JakeOutfit = "plain" | "builder" | "detective" | "reviewer" | "night" | "secretary" | "bouncer" | "morning";

/** Every persona: its name, the face that goes with it, and the work it stands for. */
export const JAKE_PERSONAS: Record<JakeOutfit, { name: string; mood: JakeMood; when: string }> = {
  plain: { name: "Jake", mood: "watching", when: "Nothing in particular: keeping watch, or just talking." },
  builder: { name: "Builder", mood: "working", when: "An agent of his is changing code: a ticket, a fix, a broken build." },
  detective: { name: "Detective", mood: "suspicious", when: "Looking into something without changing it: a question about the code, a search, a cause." },
  reviewer: { name: "Reviewer", mood: "smug", when: "Reading someone's work: a review, a second look, a comment being drafted." },
  night: { name: "Night shift", mood: "sleepy", when: "Quiet hours, or work a rule of the person started while they were away." },
  secretary: { name: "Assistant", mood: "watching", when: "Calendar, mail, reminders and lists." },
  bouncer: { name: "Bouncer", mood: "waiting", when: "Something waits for the person's yes before it goes out." },
  morning: { name: "Morning", mood: "done", when: "The morning message." },
};

type Layers = { suit: SVGElement; face: SVGElement; hat: SVGElement; held: SVGElement };
type Draw = (tag: string, attrs: Record<string, string | number>, parent?: Element) => SVGElement;

const PAW = "#CC7F54", TOE = "#B0683F";

/** Draw an outfit into Jake's layers. Returns how much larger his right eye looks (behind a magnifying glass). */
export function drawOutfit(name: JakeOutfit, { suit, face, hat, held }: Layers, el: Draw): number {
  const path = (parent: Element, d: string, fill: string, more: Record<string, string | number> = {}) => el("path", { d, fill, ...more }, parent);
  const line = (parent: Element, d: string, stroke: string, width: number, more: Record<string, string | number> = {}) => el("path", { d, fill: "none", stroke, "stroke-width": width, "stroke-linecap": "round", "stroke-linejoin": "round", ...more }, parent);
  const box = (parent: Element, x: number, y: number, width: number, height: number, rx: number, fill: string, more: Record<string, string | number> = {}) => el("rect", { x, y, width, height, rx, fill, ...more }, parent);
  const dot = (parent: Element, cx: number, cy: number, r: number, fill: string, more: Record<string, string | number> = {}) => el("circle", { cx, cy, r, fill, ...more }, parent);
  const paw = (cx: number, cy: number) => {
    box(held, cx - 19, cy - 15, 38, 31, 15, PAW);
    line(held, `M${cx - 6} ${cy + 5} v7 M${cx + 6} ${cy + 5} v7`, TOE, 3);
  };

  switch (name) {
    case "builder": {
      path(hat, "M88 102 Q88 38 150 38 Q212 38 212 102 Z", "#F4B63F");
      path(hat, "M100 96 Q100 52 136 46 L136 96 Z", "#FFCE6B");
      box(hat, 136, 32, 28, 70, 11, "#FFD98A");
      box(hat, 70, 94, 160, 15, 7.5, "#D9932B");
      const hammer = el("g", { transform: "rotate(18 244 214)" }, held);
      box(hammer, 239, 150, 11, 84, 5, "#8A5A3A");
      box(hammer, 218, 136, 54, 24, 6, "#C9D3D6");
      box(hammer, 218, 136, 16, 24, 6, "#97A5AA");
      paw(240, 222);
      paw(66, 232);
      return 0;
    }
    case "detective": {
      path(hat, "M92 98 Q92 42 122 38 Q150 54 178 38 Q208 42 208 98 Z", "#7A5F4B");
      path(hat, "M104 90 Q104 52 124 46 Q132 52 140 54 L136 90 Z", "#927460");
      box(hat, 91, 80, 118, 18, 3, "#2C211B");
      el("ellipse", { cx: 150, cy: 101, rx: 112, ry: 13, fill: "#634B3A" }, hat);
      line(held, "M210 194 L236 228", "#8A5A3A", 13);
      dot(face, 182, 162, 37, "#CFEAF0", { "fill-opacity": 0.2 });
      dot(face, 182, 162, 37, "none", { stroke: "#E3C48E", "stroke-width": 8 });
      line(face, "M160 150 Q164 138 176 135", "#FFFFFF", 5, { opacity: 0.75 });
      paw(240, 232);
      return 0.34;
    }
    case "reviewer": {
      for (const cx of [118, 182]) dot(face, cx, 162, 29, "#FFFFFF", { "fill-opacity": 0.14, stroke: "#F5EEE5", "stroke-width": 6 });
      line(face, "M147 158 Q150 154 153 158", "#F5EEE5", 6);
      line(face, "M89 156 L60 148 M211 156 L240 148", "#F5EEE5", 6);
      path(held, "M150 240 L122 226 Q116 240 122 256 Z M150 240 L178 226 Q184 240 178 256 Z", "#2E6B73");
      box(held, 141, 231, 18, 19, 6, "#8FB7BE");
      const pen = el("g", { transform: "rotate(28 242 210)" }, held);
      box(pen, 236, 140, 15, 74, 5, "#D9412F");
      path(pen, "M236 142 L243.5 118 L251 142 Z", "#F5DCC0");
      path(pen, "M240.7 127 L243.5 118 L246.3 127 Z", "#1B1512");
      box(pen, 236, 196, 15, 9, 0, "#F5EEE5");
      paw(240, 224);
      return 0;
    }
    case "night": {
      path(hat, "M82 98 Q96 26 172 32 Q250 38 262 122 Q240 98 216 98 Z", "#4A63A8");
      path(hat, "M96 92 Q108 46 160 42 Q124 58 122 92 Z", "#6480C8");
      for (const [x, y, r] of [[150, 62, 5], [186, 74, 4], [212, 58, 4.5], [168, 84, 3]]) dot(hat, x, y, r, "#F4DFA0");
      box(hat, 72, 88, 156, 22, 11, "#EEF2FA");
      dot(hat, 262, 126, 15, "#EEF2FA");
      dot(held, 52, 208, 50, "#F4C95F", { opacity: 0.38, style: "filter: blur(16px)" });
      line(held, "M38 180 Q52 158 66 180", "#C9A25C", 5);
      box(held, 34, 178, 36, 8, 4, "#C9A25C");
      box(held, 37, 186, 30, 38, 5, "#FFE9A8");
      path(held, "M52 194 Q62 206 52 219 Q42 206 52 194 Z", "#F08A35");
      box(held, 33, 222, 38, 9, 4, "#C9A25C");
      paw(60, 240);
      return 0;
    }
    case "secretary": {
      line(hat, "M58 142 Q58 66 150 66 Q242 66 242 142", "#F1F4F5", 12);
      box(hat, 42, 128, 28, 52, 13, "#25433F");
      box(hat, 230, 128, 28, 52, 13, "#25433F");
      box(hat, 47, 138, 9, 32, 4.5, "#4FB3A9");
      box(hat, 244, 138, 9, 32, 4.5, "#4FB3A9");
      line(hat, "M56 178 Q60 214 104 212", "#F1F4F5", 6);
      box(hat, 98, 204, 24, 15, 7.5, "#25433F");
      const board = el("g", { transform: "rotate(9 238 218)" }, held);
      box(board, 204, 176, 62, 78, 7, "#8A5A3A");
      box(board, 210, 186, 50, 62, 3, "#FBF6EC");
      box(board, 222, 170, 26, 13, 5, "#C9D3D6");
      line(board, "M218 200 l4 4 7 -8 M218 216 l4 4 7 -8", "#2E8C80", 4);
      line(board, "M236 201 h17 M236 217 h17 M218 233 h35", "#C9BBA6", 4);
      paw(214, 240);
      return 0;
    }
    case "bouncer": {
      // The jacket follows the curve of his own body, so it ends where he does.
      path(suit, "M56.500 194 L110 205 H190 L243.500 194 A44 44 0 0 1 200 234.500 H100 A44 44 0 0 1 56.500 194 Z", "#1B1D24");
      path(suit, "M110 204 H190 L156 234.500 H144 Z", "#F5F2EC");
      path(suit, "M142 204 H158 L154 213 L159 234.500 H141 L146 213 Z", "#B8322A");
      path(suit, "M92 201 L112 204.500 L145 234.500 H122 Z M208 201 L188 204.500 L155 234.500 H178 Z", "#30333D");
      paw(70, 232);
      paw(230, 232);
      path(face, "M82 142 H146 V158 Q142 184 118 184 Q86 184 82 142 Z M154 142 H218 Q214 184 182 184 Q158 184 154 158 Z", "#0A0A0D");
      box(face, 74, 138, 152, 11, 5, "#0A0A0D");
      line(face, "M96 154 L108 172 M168 154 L180 172", "#FFFFFF", 6, { opacity: 0.28 });
      line(hat, "M240 150 q12 6 4 14 q-10 7 2 14 q12 7 2 14 q-10 7 0 16", "#F1F4F5", 4);
      dot(hat, 240, 150, 7, "#F1F4F5");
      return 0;
    }
    case "morning": {
      box(held, 200, 186, 52, 54, 9, "#F5EEE5");
      line(held, "M252 200 q22 0 18 17 q-3 13 -20 11", "#F5EEE5", 8);
      box(held, 200, 206, 52, 11, 0, "#2E6B73");
      line(held, "M214 176 q-7 -10 0 -19 q7 -9 0 -18 M236 176 q-7 -10 0 -19 q7 -9 0 -18", "#F5EEE5", 5, { opacity: 0.5, class: "jk-steam" });
      paw(204, 234);
      return 0;
    }
    default:
      return 0;
  }
}
