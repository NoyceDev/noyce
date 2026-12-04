"use client";

import Link from "next/link";
import { useEffect, useState } from "react";
import branding from "../branding.json";
import AccountLink from "./AccountLink";
import { BrandMark } from "./BrandMark";

const NAME = branding.productName;

/** Header for every marketing page: transparent over the page, a blurred bar once you scroll. */
export default function SiteHeader() {
  const [open, setOpen] = useState(false);
  const [scrolled, setScrolled] = useState(false);

  useEffect(() => {
    const onScroll = () => setScrolled(window.scrollY > 8);
    onScroll();
    window.addEventListener("scroll", onScroll, { passive: true });
    return () => window.removeEventListener("scroll", onScroll);
  }, []);

  useEffect(() => {
    document.documentElement.classList.toggle("pm-menu-open", open);
    return () => document.documentElement.classList.remove("pm-menu-open");
  }, [open]);

  return <header className={`pm-header${scrolled || open ? " is-solid" : ""}`} onKeyDown={(event) => { if (event.key === "Escape") setOpen(false); }}>
    <div className="pm-header-inner">
      <Link className="pm-brand" href="/" aria-label={`${NAME} home`}><BrandMark /><span>{NAME}</span></Link>
      <nav id="site-navigation" className={open ? "pm-nav is-open" : "pm-nav"} aria-label="Main navigation" onClick={() => setOpen(false)}>
        <Link href="/#features">Product</Link>
        <Link href="/#agents">Agents</Link>
        <Link href="/docs">Docs</Link>
        <Link href="/changelog">Changelog</Link>
        <a href={branding.sourceRepository} rel="noopener">GitHub</a>
        <AccountLink className="pm-nav-login" />
        <Link className="pm-btn pm-btn-primary pm-nav-download" href="/downloads">Download</Link>
      </nav>
      <div className="pm-header-actions">
        <AccountLink className="pm-login" />
        <Link className="pm-btn pm-btn-primary pm-btn-sm" href="/downloads">Download</Link>
        <button className="pm-menu" type="button" aria-controls="site-navigation" aria-expanded={open} aria-label={open ? "Close menu" : "Open menu"} onClick={() => setOpen((value) => !value)}><span /><span /></button>
      </div>
    </div>
  </header>;
}
