"use client";

import type { ReactNode } from "react";

/** Jake's small chat avatar: his face, drawn once, no motion. */
export function JakeFace({ size = 32, bare = false }: { size?: number; bare?: boolean }) {
  // The same ears, head and eyes as the animated mascot (lib/jake-motion.ts), framed on a dark tile.
  return <svg className={bare ? "jk-face is-bare" : "jk-face"} width={size} height={size} viewBox={bare ? "52 44 196 196" : "28 24 244 244"} aria-hidden="true">
    {bare ? null : <rect x="28" y="24" width="244" height="244" fill="#1b1512" />}
    <path d="M60 132 L82 50 L134 102 Z" fill="#dd9064" />
    <path d="M80 78 L83.75 64 L104 88 Z" fill="#ffb38a" />
    <path d="M240 132 L218 50 L166 102 Z" fill="#dd9064" />
    <path d="M220 78 L216.25 64 L196 88 Z" fill="#ffb38a" />
    <path d="M56 138 Q56 96 100 96 H200 Q244 96 244 138 V190 A44 44 0 0 1 200 234 H100 A44 44 0 0 1 56 190 Z" fill="#dd9064" />
    <rect x="106" y="133" width="24" height="44" rx="12" fill="#1b1512" />
    <rect x="170" y="133" width="24" height="44" rx="12" fill="#1b1512" />
  </svg>;
}

/** One message from Jake, the way it reads in Noyce, on a phone or in Slack. */
export function JakeMessage({ time, children, className }: { time: string; children: ReactNode; className?: string }) {
  return <div className={`jk-msg${className ? ` ${className}` : ""}`}>
    <JakeFace />
    <div className="jk-msg-body">
      <p className="jk-msg-head"><b>Jake</b><time>{time}</time></p>
      {children}
    </div>
  </div>;
}

/** The three dots Jake shows while he writes. */
export function Typing() {
  return <span className="jk-typing" aria-hidden="true"><i /><i /><i /></span>;
}
