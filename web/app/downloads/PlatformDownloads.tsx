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
    id: "windows", name: "Windows",
    actions: [
      {label: "Download for Windows", href: "/downloads/Noyce-Setup.exe", detail: "Most Windows PCs. No administrator needed."},
      {label: "Windows on ARM", href: "/downloads/Noyce-Setup-arm64.exe", detail: "For Snapdragon and other ARM PCs"},
      {label: "Windows on ARM, no installer", href: `/downloads/Noyce-win32-arm64-${version}.zip`, detail: "ZIP"},
      {label: "Windows command line", href: `/downloads/Noyce-v${version}-windows-x64.zip`, detail: "ZIP with the setup files"},
      {label: "Windows on ARM command line", href: `/downloads/Noyce-v${armCli}-windows-arm64-cli.zip`, detail: "ZIP, without the desktop app"},
    ] as DownloadAction[], command: "irm https://noyce.dev/downloads/install.ps1 | iex",
    note: `${facts.arm64} ${facts.updates} ${facts.signing} If SmartScreen says "Windows protected your PC", click More info, then Run anyway. With Scoop: scoop bucket add noyce https://github.com/NoyceDev/scoop-noyce, then scoop install noyce. Review the release notes and SHA-256 checksums before installing.`,
    first: "The first time, Windows may warn you. Choose More info, then Run anyway.",
  },
  {
    id: "macos", name: "macOS",
    actions: [
      {label: "Download for Apple silicon", href: `/downloads/Noyce-${unix}-arm64.dmg`, detail: "Any Mac with an M chip."},
      {label: "Intel Mac", href: `/downloads/Noyce-${unix}-x64.dmg`, detail: "For Macs from before the M chips"},
      {label: "Apple silicon, no installer", href: `/downloads/Noyce-darwin-arm64-${unix}.zip`, detail: "ZIP"},
      {label: "Intel, no installer", href: `/downloads/Noyce-darwin-x64-${unix}.zip`, detail: "ZIP"},
      {label: "Apple silicon command line", href: `/downloads/noyce-v${unix}-darwin-aarch64.tar.gz`, detail: "tar.gz"},
      {label: "Intel command line", href: `/downloads/noyce-v${unix}-darwin-x86_64.tar.gz`, detail: "tar.gz"},
    ] as DownloadAction[],
    command: "curl -fsSL https://noyce.dev/downloads/install.sh | bash",
    note: trailing("macOS") + "CLI with Homebrew: brew install noycedev/noyce/noyce. Unsigned, unnotarized macOS packages verified in CI. If macOS says Noyce is damaged or cannot be verified, allow it in System Settings > Privacy & Security, or run xattr -dr com.apple.quarantine /Applications/Noyce.app. Review the release notes and SHA-256 checksums before installing.",
    first: "The first time, macOS may block it. Allow it in System Settings, under Privacy & Security.",
  },
  {
    id: "linux", name: "Linux",
    actions: [
      {label: "Download for Linux", href: `/downloads/noyce-desktop_${unix}_amd64.deb`, detail: "A .deb for Debian and Ubuntu, x64."},
      {label: "Any other Linux", href: `/downloads/Noyce-linux-x64-${unix}.zip`, detail: "The desktop app as a ZIP, x64"},
      {label: "Command line, x64", href: `/downloads/noyce-v${unix}-linux-x86_64.tar.gz`, detail: "tar.gz"},
      {label: "Command line, ARM64", href: `/downloads/noyce-v${unix}-linux-aarch64.tar.gz`, detail: "tar.gz"},
      {label: "Command line, x64 musl", href: `/downloads/noyce-v${unix}-linux-x86_64-musl.tar.gz`, detail: "For Alpine and similar"},
    ] as DownloadAction[],
    command: "curl -fsSL https://noyce.dev/downloads/install.sh | bash",
    note: trailing("Linux") + "CLI with Homebrew: brew install noycedev/noyce/noyce. Linux desktop and CLI packages verified in CI. ARM64 and musl are CLI-only distributions.",
  },
  {
    id: "android", name: "Android",
    actions: [
      {label: "Download for Android", href: `/downloads/noyce-android-${version}.apk`, detail: "Android 8 and later. Allow installs from your browser when asked."},
    ] as DownloadAction[], command: null,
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
  const [main, other, ...rest] = active.actions;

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
      <div className="pm-picker-panel" id="platform-panel" role="tabpanel" aria-labelledby={`platform-tab-${active.id}`}>
        <a className="pm-btn pm-btn-primary pm-dl" href={main.href}>{main.label}</a>
        <p>{main.detail}{other ? <> <a className="pm-dl" href={other.href}>{other.label}?</a></> : null}</p>
        {active.command && <div className="pm-install"><span>Or paste this into a terminal</span><CopyCommand command={active.command} /></div>}
        {"first" in active ? <p>{active.first} <a href="/docs/install-unsigned">Show me how</a></p> : null}
        <details key={active.id}>
          <summary>{rest.length ? "Other versions and details" : "Details"}</summary>
          {rest.length ? <ul>{rest.map((action) => <li key={action.href}><a className="pm-dl" href={action.href}>{action.label}</a> <span>{action.detail}</span></li>)}</ul> : null}
          <p>{active.note} <a href={`/downloads/SHA256SUMS-v${active.id === "macos" || active.id === "linux" ? unix : version}.txt`}>SHA-256 checksums</a></p>
        </details>
      </div>
    </section>
  );
}
