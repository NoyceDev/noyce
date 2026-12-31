"use client";

import { usePathname } from "next/navigation";
import SiteFooter from "./SiteFooter";

export default function FooterWrapper() {
  const pathname = usePathname();
  if (pathname === "/" || pathname === "/jake" || pathname.startsWith("/console") || pathname === "/join" || pathname.startsWith("/auth") || pathname.startsWith("/demo")) return null;
  return <SiteFooter />;
}
