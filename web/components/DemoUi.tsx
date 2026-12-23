"use client";
// The real app on DemoSource: no desktop, no account, no network.
import "../app-ui/app.css";
import "./demo-black.css";
import { useEffect, useState } from "react";
import { DemoSource } from "../app-ui/data/demo";
import { App } from "../app-ui/shell/App";

export default function DemoUi() {
  // Created in the browser only, like the live app.
  const [source, setSource] = useState<DemoSource | null>(null);
  const [setup, setSetup] = useState<false | "local" | "wsl">(false);
  const [initialChat, setInitialChat] = useState<string | null>(null);
  useEffect(() => {
    // The site embeds the demo with ?theme=black, so it matches the black pages; not saved.
    const params = new URLSearchParams(window.location.search);
    const theme = params.get("theme");
    if (theme === "dark" || theme === "light") document.documentElement.dataset.theme = theme;
    if (theme === "black") Object.assign(document.documentElement.dataset, { theme: "dark", black: "" });
    // ?setup=1 shows first-run setup with sample results; ?setup=wsl as if projects lived in WSL.
    // The demo checks nothing.
    const setupParam = params.get("setup");
    setSetup(setupParam === "1" ? "local" : setupParam === "wsl" ? "wsl" : false);
    const chat = params.get("chat");
    setInitialChat(chat);
    // ?beside=<chat> opens a second chat next to the first, unless this browser already has its own layout for it.
    const beside = params.get("beside");
    const panes = `noyce-workspace-resources:${chat}`;
    try { if (chat && beside && !localStorage.getItem(panes)) localStorage.setItem(panes, JSON.stringify({ version: 1, chats: [beside] })); } catch { /* storage unavailable: one chat */ }
    const next = new DemoSource();
    setSource(next);
    // ?link=<name> keeps two demos on one page in step: what is sent in one arrives in the other.
    const link = params.get("link");
    if (!link) return;
    const line = new BroadcastChannel(link);
    const send = next.send.bind(next);
    next.send = (id, text) => { line.postMessage({ chat: id, text }); return send(id, text); };
    line.onmessage = ({ data }) => { void send(data.chat, data.text); };
    return () => line.close();
  }, []);
  return <div className="gc-app-host">{source && <App source={source} embedded setupDemo={setup} initialChat={initialChat} />}</div>;
}
