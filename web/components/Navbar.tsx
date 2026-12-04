"use client";

import { usePathname } from "next/navigation";
import SiteHeader from "./SiteHeader";

// The homepage renders its own header; the web app and demo have none. Every other page, sign-in
// included, uses the marketing header.
export default function Navbar() {
  const pathname = usePathname();
  if (pathname === "/" || pathname.startsWith("/console") || pathname.startsWith("/demo")) return null;
  return <SiteHeader />;
}
