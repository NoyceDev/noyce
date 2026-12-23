import AppFrame from "./AppFrame";
import Device from "./Device";
import Perch from "./Perch";

/** What each plan has left, as the picture in the laptop says. */
const LEFT = { "claude-code": 8, codex: 64, antigravity: 81 };

/** One plan is about to run out and the next one is ready. A picture: the app itself runs further down the page. */
export default function SwitchScene() {
  return <div className="nl-switch">
    <div className="nl-tilt">
      <Perch left={LEFT} active="claude-code" />
      <Device><AppFrame chat="checkout" about="Claude Code is about to run out, with a button that says Switch to Codex" first still /></Device>
    </div>
  </div>;
}
