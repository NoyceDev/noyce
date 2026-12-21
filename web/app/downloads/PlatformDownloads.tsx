"use client";

import { useEffect, useRef, useState } from "react";
import { CopyCommand } from "../components/CopyCommand";
import packageInfo from "../../package.json";
import platformVersions from "../../platform-versions.json";
import platformFacts from "../../platforms.json";
const { version } = packageInfo;
const { facts } = platformFacts;
// macOS and Linux packages can trail a release by a few days; they keep serving their last version.
const unix = platformVersions.unix || version;
const armCli = platformVersions.windowsArm64Cli || version;
const trailing = (name: string) => (unix === version ? "" : `Noyce ${unix} for ${name}; ${version} for ${name} is on its way. `);

type DownloadAction = { label: string; href: string; detail: string };

const platforms = [
  {
    id: "windows", name: "Windows", detail: "Windows · x64 & ARM64",
    body: "Launch Claude Code, Codex and Antigravity, continue conversations, review diffs and pull requests, and keep a separate workspace terminal close at hand.",
    actions: [
      {label: "Download Windows installer", href: "/downloads/Noyce-Setup.exe", detail: "x64 setup wizard, no administrator needed"},
      {label: "Download for Windows on ARM", href: "/downloads/Noyce-Setup-arm64.exe", detail: "ARM64 setup wizard, built natively for Snapdragon and other ARM PCs"},
      {label: "Download Windows on ARM ZIP", href: `/downloads/Noyce-win32-arm64-${version}.zip`, detail: "Portable ARM64 desktop app"},
      {label: "Download ZIP", href: `/downloads/Noyce-v${version}-windows-x64.zip`, detail: "x64 CLI and setup archive"},
      {label: "Download Windows ARM64 CLI", href: `/downloads/Noyce-v${armCli}-windows-arm64-cli.zip`, detail: "The noyce command line alone, without the desktop app"},
    ] as DownloadAction[], command: "irm https://noyce.dev/downloads/install.ps1 | iex",
    note: `${facts.arm64} ${facts.updates} ${facts.signing} If SmartScreen says "Windows protected your PC", click More info, then Run anyway. With Scoop: scoop bucket add noyce https://github.com/NoyceDev/scoop-noyce, then scoop install noyce. Review the release notes and SHA-256 checksums before installing.`,
    help: true,
  },
  {
    id: "macos", name: "macOS", detail: "macOS · Apple Silicon & Intel",
    body: "Bring your agent conversations, recorded usage, worktrees and model-switch workflow into one local workspace.",
    actions: [
      {label: "Download for Apple Silicon (.dmg)", href: `/downloads/Noyce-${unix}-arm64.dmg`, detail: "Open it and drag Noyce to Applications"},
      {label: "Download for Intel (.dmg)", href: `/downloads/Noyce-${unix}-x64.dmg`, detail: "Open it and drag Noyce to Applications"},
      {label: "Download desktop ZIP (Apple Silicon)", href: `/downloads/Noyce-darwin-arm64-${unix}.zip`, detail: "macOS arm64 desktop app"},
      {label: "Download desktop ZIP (Intel)", href: `/downloads/Noyce-darwin-x64-${unix}.zip`, detail: "macOS x64 desktop app"},
      {label: "Download macOS CLI (Apple Silicon)", href: `/downloads/noyce-v${unix}-darwin-aarch64.tar.gz`, detail: "macOS arm64 archive"},
      {label: "Download macOS CLI (Intel)", href: `/downloads/noyce-v${unix}-darwin-x86_64.tar.gz`, detail: "macOS x86_64 archive"},
    ] as DownloadAction[],
    command: "curl -fsSL https://noyce.dev/downloads/install.sh | bash",
    note: trailing("macOS") + "CLI with Homebrew: brew install noycedev/noyce/noyce. Unsigned, unnotarized macOS packages verified in CI. If macOS says Noyce is damaged or cannot be verified, allow it in System Settings > Privacy & Security, or run xattr -dr com.apple.quarantine /Applications/Noyce.app. Review the release notes and SHA-256 checksums before installing.",
    help: true,
  },
  {
    id: "linux", name: "Linux", detail: "Linux · x86_64 & arm64",
    body: "Use the desktop app or the standalone CLI to run agents in parallel worktrees and inspect usage on your own machine.",
    actions: [
      {label: "Download desktop (.deb)", href: `/downloads/noyce-desktop_${unix}_amd64.deb`, detail: "Debian / Ubuntu x64"},
      {label: "Download desktop ZIP", href: `/downloads/Noyce-linux-x64-${unix}.zip`, detail: "Linux x64 portable desktop"},
      {label: "Download Linux CLI (x86_64)", href: `/downloads/noyce-v${unix}-linux-x86_64.tar.gz`, detail: "Linux x86_64 archive"},
      {label: "Download Linux CLI (arm64)", href: `/downloads/noyce-v${unix}-linux-aarch64.tar.gz`, detail: "Linux aarch64 archive"},
      {label: "Download Linux CLI (x86_64 musl)", href: `/downloads/noyce-v${unix}-linux-x86_64-musl.tar.gz`, detail: "Alpine and other musl distributions"},
    ] as DownloadAction[],
    command: "curl -fsSL https://noyce.dev/downloads/install.sh | bash",
    note: trailing("Linux") + "CLI with Homebrew: brew install noycedev/noyce/noyce. Linux desktop and CLI packages verified in CI. ARM64 and musl are CLI-only distributions.",
  },
  {
    id: "android", name: "Android", detail: "Android 8 and later",
    body: "Check your agents, limits and waiting chats from your phone, reply over the encrypted connection to your desktop, and add home-screen widgets.",
    actions: [
      {label: "Download Android app (APK)", href: `/downloads/noyce-android-${version}.apk`, detail: "Install the APK; allow installs from your browser when asked"},
    ] as DownloadAction[], command: "irm https://noyce.dev/downloads/install.ps1 | iex",
    note: "Signed APK distributed outside the Play Store. Pair it with the desktop app after signing in.",
  },
] as const;

export function detectPlatform(): (typeof platforms)[number]["id"] {
  const platform = `${navigator.userAgent} ${navigator.platform}`.toLowerCase();
  if (platform.includes("android")) return "android";
  if (platform.includes("mac") || platform.includes("iphone") || platform.includes("ipad")) return "macos";
  if (platform.includes("linux")) return "linux";
  return "windows";
}

export const platformName = { windows: "Windows", macos: "macOS", linux: "Linux", android: "Android" } as const;

/** "Download for <OS>" once mounted; a neutral label on the server keeps hydration stable. */
export function useDownloadLabel() {
  const [label, setLabel] = useState("Download");
  useEffect(() => {
    const mobile = /iphone|ipad/i.test(navigator.userAgent);
    if (!mobile) setLabel(`Download for ${platformName[detectPlatform()]}`);
  }, []);
  return label;
}

export function PlatformDownloads() {
  const [selected, setSelected] = useState<(typeof platforms)[number]["id"]>("windows");
  const tabs = useRef<Array<HTMLButtonElement | null>>([]);

  useEffect(() => setSelected(detectPlatform()), []);

  const activeIndex = platforms.findIndex(({ id }) => id === selected);
  const active = platforms[activeIndex];

  function handleKeyDown(event: React.KeyboardEvent<HTMLButtonElement>) {
    if (!["ArrowRight", "ArrowLeft", "Home", "End"].includes(event.key)) return;
    event.preventDefault();
    const next = event.key === "Home" ? 0 : event.key === "End" ? platforms.length - 1
      : (activeIndex + (event.key === "ArrowRight" ? 1 : platforms.length - 1)) % platforms.length;
    setSelected(platforms[next].id);
    tabs.current[next]?.focus();
  }

  return (
    <section className="pm-picker" aria-label="Choose your platform">
      <div className="pm-picker-tabs" role="tablist" aria-label="Operating system">
        {platforms.map((platform, index) => (
          <button
            key={platform.id}
            ref={(node) => { tabs.current[index] = node; }}
            id={`platform-tab-${platform.id}`}
            type="button"
            role="tab"
            aria-selected={selected === platform.id}
            aria-controls="platform-panel"
            tabIndex={selected === platform.id ? 0 : -1}
            onClick={() => setSelected(platform.id)}
            onKeyDown={handleKeyDown}
          >
            {platform.name}
          </button>
        ))}
      </div>
      <article className="pm-picker-panel" id="platform-panel" role="tabpanel" aria-labelledby={`platform-tab-${active.id}`}>
        <h2>{active.name}</h2>
        <p className="pm-picker-detail">{active.detail}</p>
        <p className="pm-picker-body">{active.body}</p>
        {active.command && <div className="pm-install"><span>Quick install</span><CopyCommand command={active.command} /></div>}
        {active.actions.length ? (
          <div className="pm-dl-list">
            {active.actions.map((action, index) => (
              <a className={index === 0 ? "pm-dl is-primary" : "pm-dl"} href={action.href} key={action.href}>
                <span>{action.label}</span><small>{action.detail}</small>
              </a>
            ))}
          </div>
        ) : <p className="pm-dl-none">Choose your installation path in the <a href="/docs/getting-started">getting started guide</a>.</p>}
        <p className="pm-picker-note">{active.note} <a href={`/downloads/SHA256SUMS-v${active.id === "macos" || active.id === "linux" ? unix : version}.txt`}>SHA-256 checksums</a>{"help" in active && active.help ? <> · <a href="/docs/install-unsigned">Open Noyce the first time</a></> : null}</p>
      </article>
    </section>
  );
}
