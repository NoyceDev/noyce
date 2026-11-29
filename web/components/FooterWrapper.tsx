"use client";

import { usePathname } from "next/navigation";
import MarketingFooter from "./MarketingFooter";

export default function FooterWrapper() {
  const pathname = usePathname();
  if (pathname === "/") return null;
  const isAppRoute = pathname.startsWith("/console") || pathname.startsWith("/auth") || pathname.startsWith("/demo");

  if (isAppRoute) {
    return null;
  }

  return <MarketingFooter />;
}
