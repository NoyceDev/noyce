"use client";
// The real app on DemoSource: no desktop, no account, no network.
import "../app-ui/app.css";
import { useEffect, useState } from "react";
import { DemoSource } from "../app-ui/data/demo";
import { App } from "../app-ui/shell/App";

export default function DemoUi() {
  // Created in the browser only, like the live app.
  const [source, setSource] = useState<DemoSource | null>(null);
  useEffect(() => setSource(new DemoSource()), []);
  return <div className="gc-app-host">{source && <App source={source} embedded />}</div>;
}
