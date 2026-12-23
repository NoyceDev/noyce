"use client";

import { useEffect, useId, useRef, useState } from "react";
import { IPhone } from "../jake/JakePhone";
import AppFrame from "./AppFrame";
import Device from "./Device";
import { SceneButton } from "./parts";
import { useScene } from "./useScene";

/** One chat in the real app on two screens: the agent asks at the desk and gets its answer from the phone. */
export default function PhoneScene() {
  const root = useRef<HTMLDivElement>(null);
  const link = `noyce-demo${useId()}`;
  const answered = useRef(false);
  const [run, setRun] = useState(0);
  const [ready, setReady] = useState({ desk: false, phone: false });
  // On a phone the laptop is not on the page, so there is nothing to wait for.
  const live = ready.phone && (ready.desk || !root.current?.querySelector<HTMLElement>(".nl-desk")?.offsetParent);
  const { beat, go, control } = useScene(root, [2600, live ? 2400 : undefined, 2600], 0);

  // Both screens listen on the same line, so an answer typed into the phone by hand reaches the laptop as well.
  useEffect(() => {
    const line = new BroadcastChannel(link);
    line.onmessage = () => { if (!answered.current) { answered.current = true; go(2); } };
    if (beat === 0 && answered.current) { answered.current = false; setReady({ desk: false, phone: false }); setRun((n) => n + 1); }
    if (beat === 2 && !answered.current) { answered.current = true; line.postMessage({ chat: "pipeline", text: "Yes, wait for it." }); }
    return () => line.close();
  }, [beat, link]); // eslint-disable-line react-hooks/exhaustive-deps

  return <div className="nl-away" ref={root} data-away={beat >= 1 || undefined}>
    <div className="nl-desk" aria-hidden="true" inert><Device><AppFrame key={run} chat="pipeline" about="the chat at your desk" link={link} onReady={() => setReady((it) => ({ ...it, desk: true }))} /></Device></div>
    <div className="nl-phone"><IPhone>
      <AppFrame key={run} chat="pipeline" about="the same chat on your phone" phone link={link} onReady={() => setReady((it) => ({ ...it, phone: true }))} />
      <span className="ap-home" aria-hidden="true" />
    </IPhone></div>
    <SceneButton control={control} />
  </div>;
}
