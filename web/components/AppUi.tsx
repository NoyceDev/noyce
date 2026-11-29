"use client";
// The website and the Android app run the same app as the desktop, reading through the account.
import "../app-ui/app.css";
import { useEffect, useState } from "react";
import { AccountSource } from "../app-ui/data/account";
import { App } from "../app-ui/shell/App";
import AppLockGate from "./AppLockGate";
import { syncNativeBars } from "../lib/theme";

export default function AppUi() {
  // The account source opens a live connection, so it is created in the browser only,
  // never while the page is prerendered on the server.
  const [source, setSource] = useState<AccountSource | null>(null);
  useEffect(() => {
    setSource(new AccountSource());
    // Paint the Android status and navigation bars with the app background.
    syncNativeBars();
  }, []);
  return (
    <AppLockGate>
      <div className="gc-app-host">{source && <App source={source} />}</div>
    </AppLockGate>
  );
}
