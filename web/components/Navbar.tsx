"use client";

import { usePathname } from "next/navigation";
import SiteHeader from "./SiteHeader";

// The homepage renders its own header; the web app, the demo and a guest's chat have none. Every other page, sign-in
// included, uses the marketing header.
export default function Navbar() {
  const pathname = usePathname();
  if (pathname === "/" || pathname.startsWith("/console") || pathname === "/join" || pathname.startsWith("/demo")) return null;
  return <SiteHeader />;
}
