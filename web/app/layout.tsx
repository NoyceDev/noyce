import branding from "../branding.json";
import type { Metadata, Viewport } from "next";
import "./globals.css";
import "./noyce-console.css";
import "./controls.css";
import "./site.css";
import Navbar from "../components/Navbar";
import FooterWrapper from "../components/FooterWrapper";

export const metadata: Metadata = {
  metadataBase: new URL(branding.baseUrl),
  title: { default: "Noyce — The Agentic Development Environment for AI Coding Agents", template: "%s | Noyce" },
  description: `${branding.description}. Run Claude Code, Codex and Antigravity in parallel worktrees, review diffs and pull requests, switch agents when a limit runs out, and approve from your phone.`,
  keywords: ["AI coding agents", "Claude Code", "OpenAI Codex", "Antigravity", "agent orchestrator", "switch AI models", "remote AI agent control", "AI developer tools", "multi-agent"],
  authors: [{ name: "Wahaj", url: "https://github.com/mwahaj36" }], creator: "Wahaj", publisher: "Noyce",
  robots: { index: true, follow: true, googleBot: { index: true, follow: true } },
  manifest: "/manifest.webmanifest",
  icons: { icon: "/noyce-icon.svg", apple: "/icons/noyce-maskable-192.png" },
  appleWebApp: {
    capable: true,
    statusBarStyle: "black-translucent",
    title: "Noyce",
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
        <meta name="theme-color" content="#000000" />
        <meta name="apple-mobile-web-app-capable" content="yes" />
        <meta name="apple-mobile-web-app-status-bar-style" content="black-translucent" />
        <link rel="apple-touch-icon" href="/icons/noyce-maskable-192.png" />
        {/* Before any app code runs, copy older storage (app lock, theme,
            quick actions, pairing state) to the noyce-* names once, so nobody loses a setting or their lock. */}
        <script dangerouslySetInnerHTML={{ __html: `(function(){[window.localStorage,window.sessionStorage].forEach(function(s){try{var k=[],i,o,n;for(i=0;i<s.length;i++){o=s.key(i);if(o&&o.indexOf('gnomcode')===0)k.push(o);}for(i=0;i<k.length;i++){n='noyce'+k[i].slice(8);if(s.getItem(n)===null)s.setItem(n,s.getItem(k[i]));}}catch(_){}});})();` }} />
        <script dangerouslySetInnerHTML={{ __html: `(function(){try{var d=document.documentElement,t=localStorage.getItem('noyce-theme'),c=/^\\/console(\\/|$)/.test(location.pathname);if(t==='light'||t==='dark')d.dataset.theme=t;else if(c&&t!=='system')d.dataset.theme='dark';if(localStorage.getItem('noyce-contrast')==='high')d.dataset.contrast='high';if(c){var g=localStorage.getItem('noyce-ground-'+(d.dataset.theme||(matchMedia('(prefers-color-scheme: light)').matches?'light':'dark')));if(/^#[0-9a-f]{6}$/.test(g))d.style.setProperty('--canvas',g);}}catch(_){}})();` }} />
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
