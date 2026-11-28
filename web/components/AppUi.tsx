"use client";
// The website and the Android app run the same app as the desktop, reading through the account.
import "../app-ui/app.css";
import { useState } from "react";
import { AccountSource } from "../app-ui/data/account";
import { App } from "../app-ui/shell/App";
import AppLockGate from "./AppLockGate";
import { syncNativeBars } from "../lib/theme";
import { useEffect } from "react";

export default function AppUi() {
  const [source] = useState(() => new AccountSource());
  // Paint the Android status and navigation bars with the app background.
  useEffect(() => { syncNativeBars(); }, []);
  return (
    <AppLockGate>
      <div className="gc-app-host"><App source={source} /></div>
    </AppLockGate>
  );
}
