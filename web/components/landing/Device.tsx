import type { ReactNode } from "react";

/** The app on the thing you would use it on: a laptop, or a phone when the page itself is on a phone. */
export default function Device({ children }: { children: ReactNode }) {
  return <div className="nl-device">
    <div className="nl-lid"><span className="nl-notch" aria-hidden="true" /><div className="nl-screen">{children}</div></div>
    <div className="nl-base" aria-hidden="true" />
  </div>;
}
