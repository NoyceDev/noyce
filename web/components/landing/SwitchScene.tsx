"use client";

import { useEffect, useRef, useState } from "react";
import AppFrame from "./AppFrame";
import Device from "./Device";
import Perch from "./Perch";
import { SceneButton, type AgentId } from "./parts";
import { useScene } from "./useScene";

/** What each plan has left at every beat. It ends on what the app in the laptop says (web/app-ui/data/demo.ts). */
const LEFT: Record<AgentId, number[]> = { "claude-code": [31, 17, 8, 8, 8], codex: [64, 64, 64, 64, 61], antigravity: [81, 81, 81, 81, 81] };

const isSwitch = (it: Element | null | undefined) => it?.textContent?.trim() === "Switch to Codex";

/** One plan runs out and the next one carries on, in the real app. Pressing its button yourself works too. */
export default function SwitchScene() {
  const root = useRef<HTMLDivElement>(null);
  const frame = useRef<HTMLIFrameElement>(null);
  const pressed = useRef(false);
  const [run, setRun] = useState(0);
  const [live, setLive] = useState(false);
  const { beat, go, control } = useScene(root, [2400, 2200, live ? 2600 : undefined, 2600], 2);
  const active: AgentId = beat >= 3 ? "codex" : "claude-code";
  const left = Object.fromEntries((Object.keys(LEFT) as AgentId[]).map((id) => [id, LEFT[id][beat]])) as Record<AgentId, number>;

  // The story presses the app's own button, as soon as the app is there to be pressed.
  useEffect(() => {
    if (beat < 3) {
      if (beat === 0 && pressed.current) { pressed.current = false; setLive(false); setRun((n) => n + 1); }
      return;
    }
    const press = () => {
      if (pressed.current) return true;
      const button = [...frame.current?.contentDocument?.querySelectorAll("button") ?? []].find(isSwitch);
      button?.click();
      return Boolean(button);
    };
    if (press()) return;
    const timer = window.setInterval(() => { if (press()) window.clearInterval(timer); }, 300);
    return () => window.clearInterval(timer);
  }, [beat]);

  return <div className="nl-switch">
    <div className="nl-tilt" ref={root}>
      <Perch left={left} active={active} />
      <Device><AppFrame key={run} ref={frame} chat="checkout" about="a chat moves from Claude Code to Codex" first
        onReady={(page) => {
          setLive(true);
          page.addEventListener("click", (event) => {
            if (pressed.current || !isSwitch((event.target as Element).closest("button"))) return;
            pressed.current = true;
            go(3);
          }, true);
        }} /></Device>
    </div>
    <SceneButton control={control} />
  </div>;
}
