import branding from "../branding.json";
import type { Metadata, Viewport } from "next";
import "./globals.css";
import "./gnomcode-console.css";
import "./controls.css";
import "./site.css";
import Navbar from "../components/Navbar";
import FooterWrapper from "../components/FooterWrapper";

export const metadata: Metadata = {
  metadataBase: new URL(branding.baseUrl),
  title: { default: "Gnomcode — The Agentic Development Environment for AI Coding Agents", template: "%s | Gnomcode" },
  description: "Open-source Agentic Development Environment. Run Claude Code, Codex and Antigravity in parallel worktrees, review diffs and pull requests, switch agents when a limit runs out, and approve from your phone.",
  keywords: ["AI coding agents", "Claude Code", "OpenAI Codex", "Antigravity", "agent orchestrator", "switch AI models", "remote AI agent control", "AI developer tools", "multi-agent"],
  authors: [{ name: "Wahaj", url: "https://github.com/mwahaj36" }], creator: "Wahaj", publisher: "Gnomcode",
  robots: { index: true, follow: true, googleBot: { index: true, follow: true } },
  manifest: "/manifest.webmanifest",
  icons: { icon: "/gnomcode-mark.svg", apple: "/icons/gnomcode-192.png" },
  appleWebApp: {
    capable: true,
    statusBarStyle: "black-translucent",
    title: "Gnomcode",
  },
};

// viewport-fit=cover lets the installed app draw under the notch; the console pads with env(safe-area-inset-*).
// resizes-content shrinks the page above an open phone keyboard, so panes pinned to the bottom (the
// terminal, the message box) stay visible instead of sitting behind the keyboard.
export const viewport: Viewport = { width: "device-width", initialScale: 1, viewportFit: "cover", interactiveWidget: "resizes-content" };

export default function RootLayout({
  children,
}: {
  children: React.ReactNode;
}) {
  return (
    <html suppressHydrationWarning lang="en">
      <head>
        <meta name="theme-color" content="#070708" />
        <meta name="apple-mobile-web-app-capable" content="yes" />
        <meta name="apple-mobile-web-app-status-bar-style" content="black-translucent" />
        <link rel="apple-touch-icon" href="/icons/gnomcode-192.png" />
        <script dangerouslySetInnerHTML={{ __html: `(function(){try{var t=localStorage.getItem('gnomcode-theme');if(t==='light'||t==='dark')document.documentElement.dataset.theme=t;if(localStorage.getItem('gnomcode-contrast')==='high')document.documentElement.dataset.contrast='high';}catch(_){}})();` }} />
        <script dangerouslySetInnerHTML={{ __html: `(function(){if(typeof window!=='undefined'&&'serviceWorker' in navigator){window.addEventListener('load',function(){navigator.serviceWorker.register('/sw.js').catch(function(){});});}})();` }} />
      </head>
      <body className="bg-bg text-[var(--sp-text)] antialiased min-h-screen flex flex-col font-sans">
        <a className="sp-global-skip" href="#main-content">Skip to content</a>
        <Navbar />
        <main id="main-content" className="flex-1">{children}</main>
        <FooterWrapper />
      </body>
    </html>
  );
}
