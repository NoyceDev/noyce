"use client";

import Link from "next/link";
import { usePathname } from "next/navigation";
import { useEffect, useState } from "react";
import branding from "../branding.json";
import AccountLink from "./AccountLink";
import { BrandMark } from "./BrandMark";
import { JakeFace } from "./jake/JakeChat";

const NAME = branding.productName;

/** Header for every marketing page: transparent over the page, a blurred bar once you scroll. */
export default function SiteHeader() {
  const [open, setOpen] = useState(false);
  const [scrolled, setScrolled] = useState(false);
  const pathname = usePathname() ?? "/";
  const [section, setSection] = useState<string | null>(null);

  // On the home page, Product and Agents mark themselves while their section is on screen.
  useEffect(() => {
    if (pathname !== "/" || typeof IntersectionObserver === "undefined") { setSection(null); return; }
    const ids = ["features", "agents"];
    const seen = new Set<string>();
    const observer = new IntersectionObserver((entries) => {
      for (const entry of entries) { if (entry.isIntersecting) seen.add(entry.target.id); else seen.delete(entry.target.id); }
      setSection(ids.find((id) => seen.has(id)) ?? null);
    }, { rootMargin: "-45% 0px -45% 0px" });
    for (const id of ids) { const node = document.getElementById(id); if (node) observer.observe(node); }
    return () => observer.disconnect();
  }, [pathname]);

  const current = (href: string) => {
    if (href.startsWith("/#")) return section === href.slice(2) ? "location" as const : undefined;
    return pathname === href || pathname.startsWith(`${href}/`) ? "page" as const : undefined;
  };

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
        <Link href="/#features" aria-current={current("/#features")}>Product</Link>
        <Link href="/#agents" aria-current={current("/#agents")}>Agents</Link>
        <Link className="pm-nav-jake" href="/jake" aria-current={current("/jake")}><JakeFace size={20} bare />Jake</Link>
        <Link href="/docs" aria-current={current("/docs")}>Docs</Link>
        <Link href="/changelog" aria-current={current("/changelog")}>Changelog</Link>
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
