"use client";
// The website and the Android app run the same app as the desktop, reading through the account.
import "../app-ui/app.css";
import { useEffect, useState } from "react";
import { AccountSource } from "../app-ui/data/account";
import { App } from "../app-ui/shell/App";
import { startShellUpdate } from "../app-ui/ui/shell-update";
import AppLockGate from "./AppLockGate";
import { applyTextSize, readTextSize, showThemeMode } from "../lib/theme";

const MOVED_DISMISSED = "noyce-moved-notice-dismissed";

/**
 * The Android app moved to noyce.dev from its earlier address (moved=gnomcode is a hidden URL flag). Its sign-in and pairing
 * key stayed with the old address (the key cannot be exported), so the first launch after the update
 * opens /console?moved=gnomcode and this explains the one-time sign-in and re-pair.
 */
function MovedNotice() {
  const [open, setOpen] = useState(false);
  useEffect(() => {
    const url = new URL(window.location.href);
    if (url.searchParams.get("moved") !== "gnomcode") return;
    url.searchParams.delete("moved");
    window.history.replaceState(null, "", url.pathname + url.search + url.hash);
    try { if (localStorage.getItem(MOVED_DISMISSED)) return; } catch { /* storage unavailable */ }
    setOpen(true);
  }, []);
  if (!open) return null;
  const dismiss = () => {
    try { localStorage.setItem(MOVED_DISMISSED, "1"); } catch { /* storage unavailable */ }
    setOpen(false);
  };
  return (
    <div className="gc-moved-notice" role="status">
      <p>
        <strong>This app has a new home.</strong> Sign in and pair your desktop again to reconnect this phone.
        Your chats and history are safe on your desktop. If you used an app lock, set it again in Settings.
      </p>
      <button type="button" onClick={dismiss}>Got it</button>
    </div>
  );
}

export default function AppUi() {
  // The account source opens a live connection, so it is created in the browser only,
  // never while the page is prerendered on the server.
  const [source, setSource] = useState<AccountSource | null>(null);
  useEffect(() => {
    startShellUpdate();
    setSource(new AccountSource());
    // Dark unless the person chose otherwise; this also paints the Android status and navigation bars.
    showThemeMode();
    applyTextSize(readTextSize());
  }, []);
  return (
    <AppLockGate>
      <MovedNotice />
      <div className="gc-app-host">{source && <App source={source} />}</div>
    </AppLockGate>
  );
}
