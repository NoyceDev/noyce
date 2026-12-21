"use client";
// The real app on DemoSource: no desktop, no account, no network.
import "../app-ui/app.css";
import { useEffect, useState } from "react";
import { DemoSource } from "../app-ui/data/demo";
import { App } from "../app-ui/shell/App";

export default function DemoUi() {
  // Created in the browser only, like the live app.
  const [source, setSource] = useState<DemoSource | null>(null);
  const [setup, setSetup] = useState<false | "local" | "wsl">(false);
  const [initialChat, setInitialChat] = useState<string | null>(null);
  useEffect(() => {
    // The homepage embeds the demo with ?theme=dark so it matches the black site; not saved.
    const params = new URLSearchParams(window.location.search);
    const theme = params.get("theme");
    if (theme === "dark" || theme === "light") document.documentElement.dataset.theme = theme;
    // ?setup=1 shows first-run setup with sample results; ?setup=wsl as if projects lived in WSL.
    // The demo checks nothing.
    const setupParam = params.get("setup");
    setSetup(setupParam === "1" ? "local" : setupParam === "wsl" ? "wsl" : false);
    setInitialChat(params.get("chat"));
    setSource(new DemoSource());
  }, []);
  return <div className="gc-app-host">{source && <App source={source} embedded setupDemo={setup} initialChat={initialChat} />}</div>;
}
