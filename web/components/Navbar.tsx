"use client";

import { usePathname } from "next/navigation";
import MarketingNavbar from "./MarketingNavbar";
import SiteHeader from "./SiteHeader";

// The homepage renders its own header; the web app and demo have none. /auth belongs to the
// account console and keeps its header with the theme control. Every other page is marketing.
export default function Navbar() {
  const pathname = usePathname();
  if (pathname === "/" || pathname.startsWith("/console") || pathname.startsWith("/demo")) return null;
  if (pathname.startsWith("/auth")) return <MarketingNavbar showTheme />;
  return <SiteHeader />;
}
