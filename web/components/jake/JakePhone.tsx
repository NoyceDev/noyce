"use client";

import type { ReactNode } from "react";
import { JakeFace, Typing } from "./JakeChat";
import type { CrewMember } from "./crew";

const line = { fill: "none", stroke: "currentColor", strokeWidth: 1.5, strokeLinecap: "round", strokeLinejoin: "round" } as const;
const Icon = ({ d, size = 18 }: { d: string; size?: number }) => <svg viewBox="0 0 18 18" width={size} height={size} aria-hidden="true"><path d={d} {...line} /></svg>;

const TABS = [
  { name: "Chats", d: "M2.5 3h13v9.5H6L2.5 15.500z" },
  { name: "Jake", d: "" },
  { name: "Tasks", d: "M9 1.5 16.5 9 9 16.5 1.5 9zM9 6l3 3-3 3-3-3z" },
  { name: "Hosts", d: "M2 3h14v9.500H2zM6 15.500h6" },
  { name: "Settings", d: "M9 6.200a2.8 2.8 0 1 0 0 5.6 2.8 2.8 0 0 0 0-5.600zM7.6 1.800h2.800l.4 2 1.5.9 1.9-.7 1.4 2.4-1.5 1.300v1.700l1.5 1.3-1.4 2.4-1.9-.7-1.5.9-.4 2H7.600l-.4-2-1.5-.9-1.9.7-1.4-2.4 1.5-1.300V8.200L2.4 6.900l1.4-2.4 1.9.7 1.5-.9z" },
];

/** The phone itself: frame, keys, island and status bar around a 393 x 852 screen. */
export function IPhone({ lock = false, children }: { lock?: boolean; children: ReactNode }) {
  return <div className="jk-iphone">
    <i className="jk-key is-action" /><i className="jk-key is-up" /><i className="jk-key is-down" /><i className="jk-key is-power" />
    <div className="jk-glass">
      <div className={lock ? "ap is-lock" : "ap"}>
        <div className="ap-status" aria-hidden="true">
          <b>{lock ? "" : "9:41"}</b><span className="ap-island" />
          <svg viewBox="0 0 78 14" width="78" height="14"><g fill="currentColor"><rect x="0" y="8.5" width="3.2" height="4.5" rx="1" /><rect x="5" y="6" width="3.2" height="7" rx="1" /><rect x="10" y="3.5" width="3.2" height="9.5" rx="1" /><rect x="15" y="1" width="3.2" height="12" rx="1" /><path d="M33 3c2.7 0 5.2 1 7 2.800l1.3-1.400A12 12 0 0 0 33 1a12 12 0 0 0-8.3 3.400L26 5.800A10 10 0 0 1 33 3zm0 4.200c1.6 0 3 .6 4.1 1.600l1.4-1.400A8 8 0 0 0 33 5.200a8 8 0 0 0-5.5 2.200l1.4 1.400A6 6 0 0 1 33 7.200zM33 9.400c-.9 0-1.7.3-2.3.9L33 12.700l2.3-2.400c-.6-.6-1.4-.9-2.3-.9z" /><rect x="51" y="2.8" width="19" height="8.4" rx="2.2" /></g><rect x="49.2" y="1" width="22.6" height="12" rx="3.8" fill="none" stroke="currentColor" opacity=".45" /><path d="M73.5 5v4c.9-.3 1.5-1.1 1.5-2s-.6-1.7-1.5-2z" fill="currentColor" opacity=".5" /></svg>
        </div>
        {children}
      </div>
    </div>
  </div>;
}

/** His message on the lock screen. */
export function JakeLockScreen({ text }: { text: string }) {
  return <IPhone lock>
    <p className="ap-date">Wednesday, December 23</p>
    <p className="ap-clock">9:41</p>
    <div className="ap-push"><JakeFace size={42} /><p><b>Jake<time>now</time></b>{text}</p></div>
  </IPhone>;
}

/** The app around a conversation: the bar with his name, the box to write in and the tabs. */
export function AppScreen({ typing, onBack, children }: { typing: boolean; onBack?: () => void; children: ReactNode }) {
  return <IPhone>
    <div className="ap-bar">
      {onBack ? <button type="button" className="ap-ico" aria-label="Close the chat" onClick={onBack}><Icon d="M11 3.500 5.5 9l5.5 5.500" size={22} /></button> : <span className="ap-ico"><Icon d="M2.5 3h13v12h-13zM6.5 3v12" /></span>}
      <JakeFace size={38} bare />
      <p><b>Jake</b><span><i />{typing ? "typing" : "online"}</span></p>
      <span className="ap-ico"><Icon d="M8 2.500a5.5 5.5 0 1 0 0 11 5.5 5.5 0 0 0 0-11zM12 12l3.5 3.5" /></span>
      <span className="ap-ico"><Icon d="M1.5 9.500h3L7 3l4 12 2-5.500h3.5" /></span>
    </div>
    {children}
    <div className="ap-write" aria-hidden="true"><Icon d="M15 8.5 9 14.500a3.7 3.7 0 0 1-5.3-5.300l6.3-6.300a2.5 2.5 0 0 1 3.5 3.500L7.5 12.500a1.2 1.2 0 0 1-1.7-1.700L11 5.5" /><span>Message Jake</span><Icon d="M9 15V3.500M4.5 8 9 3.5 13.5 8" /></div>
    <div className="ap-tabs" aria-hidden="true">{TABS.map((it) => <span key={it.name} className={it.name === "Jake" ? "is-on" : undefined}>{it.d ? <Icon d={it.d} /> : <JakeFace size={22} bare />}{it.name}</span>)}</div>
    <span className="ap-home" aria-hidden="true" />
  </IPhone>;
}

type Props = { who: CrewMember; beat: number; answer: "yes" | "no" | null; onAnswer: (yes: boolean) => void };

/**
 * Jake's conversation as the app shows it on a phone: same colours, sizes and parts, drawn at 393 x 852 and
 * scaled by the frame around it. When the app's screen changes (web/app-ui/screens/Jake.tsx), change this too.
 */
export default function JakePhone({ who, beat, answer, onAnswer }: Props) {
  const typing = beat === 1 || beat === 3;
  return <AppScreen typing={typing}>
        <div className="ap-thread" key={who.id}><div className="ap-lines">
          <p className="ap-day">Today</p>
          <p className="ap-bub is-you">{who.you}<time>9:38 AM</time></p>
          {beat >= 2 ? <p className="ap-bub">{who.jake[0]}<time>9:38 AM</time></p> : null}
          {beat >= 4 ? <>
            <p className="ap-bub">{who.jake[1]}<time>9:41 AM</time></p>
            {who.card ? <div className="ap-card"><Icon d={who.card.icon === "day" ? "M2.5 4h13v11.500h-13zM2.5 7.500h13M6 2v3.500M12 2v3.5" : "M5 2.500v9M5 11.500a2 2 0 1 0 0 4 2 2 0 0 0 0-4zM13 2.500a2 2 0 1 0 0 4 2 2 0 0 0 0-4zM13 6.500c0 4-4 4-6.5 5.5"} size={16} /><p><b>{who.card.title}</b><span>{who.card.kind} · {answer === "yes" ? "Sent" : "Not sent"}</span></p><Icon d="M5 7l4 4 4-4" size={14} /><p className="ap-card-body">{who.card.body}</p></div> : null}
            {answer === null ? <div className="ap-acts">
              <button type="button" className="is-go" onClick={() => onAnswer(true)}><Icon d="M9 15V3.500M4.5 8 9 3.5 13.5 8" size={16} />{who.go}</button>
              <button type="button" onClick={() => onAnswer(false)}>Not yet</button>
            </div> : <>
              <p className="ap-bub is-you">{answer === "yes" ? "Yes" : "Not yet"}<time>9:41 AM</time></p>
              <p className="ap-bub">{answer === "yes" ? who.yes : "Fine. It stays here."}<time>9:41 AM</time></p>
            </>}
          </> : null}
          {typing ? <p className="ap-bub is-typing"><Typing /></p> : null}
        </div></div>
  </AppScreen>;
}
