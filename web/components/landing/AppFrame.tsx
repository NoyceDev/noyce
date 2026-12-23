"use client";

import { useEffect, useState } from "react";
import branding from "../../branding.json";

type Props = { chat: string; about: string; beside?: string; link?: string; first?: boolean; phone?: boolean; still?: boolean; onReady?: () => void };

/**
 * The real app, in black, with made-up projects. A picture of the same screen is there from the start, so the
 * device never arrives switched off; the app takes its place once it has settled, unless `still`. The pictures are
 * taken by readme-record/landing.record.ts.
 */
export default function AppFrame({ chat, about, beside, link, first = false, phone = false, still = false, onReady }: Props) {
  const [open, setOpen] = useState(false);
  useEffect(() => {
    if (still) return;
    if (document.readyState === "complete") { setOpen(true); return; }
    const start = () => setOpen(true);
    window.addEventListener("load", start, { once: true });
    return () => window.removeEventListener("load", start);
  }, [still]);
  const show = (frame: HTMLIFrameElement) => {
    const timer = window.setInterval(() => {
      const page = frame.contentDocument;
      if (!frame.isConnected) window.clearInterval(timer);
      if (!page || page.documentElement.dataset.black === undefined || !page.querySelector(".gc-app-host textarea")) return;
      window.clearInterval(timer);
      window.setTimeout(() => { frame.dataset.shown = ""; onReady?.(); }, 700);
    }, 80);
  };
  const query = new URLSearchParams({ theme: "black", chat, ...(beside ? { beside } : {}), ...(link ? { link } : {}) });
  return <div className="nl-frame">
    <picture>
      {phone ? null : <source media="(max-width: 700px)" srcSet={`/media/landing/${chat}-phone.webp`} />}
      <img src={`/media/landing/${chat}${phone ? "-phone" : ""}.webp`} alt={still ? about : ""} loading={first ? "eager" : "lazy"} fetchPriority={first ? "high" : undefined} />
    </picture>
    {open ? <iframe src={`/demo?${query}`} title={`${branding.productName}: ${about}`} loading={first ? "eager" : "lazy"} onLoad={(event) => show(event.currentTarget)} /> : null}
  </div>;
}
