"use client";
// The website and the Android app run the same app as the desktop, reading through the account.
import "../app-ui/app.css";
import { useState } from "react";
import { AccountSource } from "../app-ui/data/account";
import { App } from "../app-ui/shell/App";
import AppLockGate from "./AppLockGate";

export default function AppUi() {
  const [source] = useState(() => new AccountSource());
  return (
    <AppLockGate>
      <div className="gc-app-host"><App source={source} /></div>
    </AppLockGate>
  );
}
