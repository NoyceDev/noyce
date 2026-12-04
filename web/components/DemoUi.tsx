"use client";
// The real app on DemoSource: no desktop, no account, no network.
import "../app-ui/app.css";
import { useEffect, useState } from "react";
import { DemoSource } from "../app-ui/data/demo";
import { App } from "../app-ui/shell/App";

export default function DemoUi() {
  // Created in the browser only, like the live app.
  const [source, setSource] = useState<DemoSource | null>(null);
  useEffect(() => {
    // The homepage embeds the demo with ?theme=dark so it matches the black site; not saved.
    const theme = new URLSearchParams(window.location.search).get("theme");
    if (theme === "dark" || theme === "light") document.documentElement.dataset.theme = theme;
    setSource(new DemoSource());
  }, []);
  return <div className="gc-app-host">{source && <App source={source} embedded />}</div>;
}
