"use client";

import { useRef, type PointerEvent, type ReactNode } from "react";
import JakeMascot from "../jake/JakeMascot";
import { Mark, type AgentId } from "./parts";

/** Something standing on the laptop. It can be picked up, and drops back where it stood. */
function Thing({ className, children }: { className: string; children: ReactNode }) {
  const from = useRef<{ x: number; y: number } | null>(null);
  const move = (event: PointerEvent<HTMLDivElement>) => {
    if (!from.current) return;
    const x = event.clientX - from.current.x, y = event.clientY - from.current.y;
    event.currentTarget.style.translate = `${x}px ${y}px`;
    event.currentTarget.style.rotate = `${Math.max(-24, Math.min(24, x / 9))}deg`;
  };
  const drop = (event: PointerEvent<HTMLDivElement>) => {
    from.current = null;
    event.currentTarget.removeAttribute("data-held");
    event.currentTarget.style.translate = event.currentTarget.style.rotate = "";
  };
  return <div className={`nl-thing ${className}`} onPointerMove={move} onPointerUp={drop} onPointerCancel={drop} onPointerDown={(event) => {
    from.current = { x: event.clientX, y: event.clientY };
    event.currentTarget.setPointerCapture(event.pointerId);
    event.currentTarget.setAttribute("data-held", "");
  }}>{children}</div>;
}

/** Jake and the plans, standing on the edge of the screen. A plan drains like a tank as it is used up. */
export default function Perch({ left, active }: { left: Record<AgentId, number>; active: AgentId }) {
  return <div className="nl-perch" aria-hidden="true">
    <Thing className="is-jake"><JakeMascot decorative mood={left["claude-code"] < 10 && active === "claude-code" ? "waiting" : "watching"} /></Thing>
    {(Object.keys(left) as AgentId[]).map((id) => <Thing key={id} className={`nl-tank is-${id}${id === active ? " is-on" : ""}${left[id] < 10 ? " is-out" : ""}`}>
      <i style={{ scale: `1 ${left[id] / 100}` }} /><Mark id={id} size={64} /><b>{left[id]}% left</b>
    </Thing>)}
  </div>;
}
