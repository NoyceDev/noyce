"use client";
// What a guest sees: somebody the owner of a computer lets see a chat. The page talks to that
// computer alone, through the relay, in frames only the two can open. It needs no account.
import "../app-ui/app.css";
import { type FormEvent, useCallback, useEffect, useMemo, useRef, useState } from "react";
import branding from "../branding.json";
import type { Message, Source } from "../app-ui/data/source";
import { spokenCode, until } from "../app-ui/data/guests";
import { splitAttachmentsText } from "../app-ui/shell/sources";
import { GrowingReply } from "../app-ui/ui/GrowingReply";
import { Icon } from "../app-ui/ui/Icon";
import { ReplyMarkdown } from "../app-ui/ui/ReplyMarkdown";
import { splitSideContext } from "../app-ui/ui/side-chat";
import { ToLatest } from "../app-ui/ui/ToLatest";
import { agentName } from "../app-ui/ui/format";
import { forgetRoom, GuestLink, keepRoom, keptRoom, parseInvitation, secretUsed } from "../lib/guest-link.mjs";
import { applyTextSize, readTextSize, showThemeMode } from "../lib/theme";

type State = { state: string; code?: string; name?: string; level?: string; ends_at?: number };
type Room = { room: string; key: string; name: string; keys: { publicHex: string }; secret?: string };
type GuestChat = { id: string; title: string | null; agent: string | null; working: boolean };
type Said = { id: string; role: "user" | "assistant" | "tool"; at: string; text: string | null; tool: string | null };
type Suggestion = { id: string; text: string; state: string };

const PAGE = 100;
/** How long a chat may be quiet before it is asked for again, should a notice have been lost. */
const AGAIN_MS = 60_000;

const STATES: Record<string, [string, string]> = {
  broken: ["This link is not complete", "Ask for it again, and open the whole link."],
  used: ["Open the whole link again", "This address alone does not open the chat. If you used the link before, here or in another browser, ask for a new one."],
  refused: ["You cannot come in with this link", "It was used already, has run out, or was taken back. Ask for a new one."],
  ended: ["Your access has ended", "Ask for a new link if you still need to see the chat."],
  storage: ["This browser cannot keep your access", "Private windows and blocked site data prevent it. Open the link in a normal window."],
};

function Notice({ of }: { of: [string, string] }) {
  return <main className="screen signin-screen"><div role="status"><h1>{of[0]}</h1><p className="muted">{of[1]}</p></div></main>;
}

/** Who they are, before anything connects. */
function NameForm({ onJoin }: { onJoin: (name: string) => Promise<void> }) {
  const [name, setName] = useState("");
  const [busy, setBusy] = useState(false);
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (busy || !name.trim()) return;
    setBusy(true);
    void onJoin(name.trim()).finally(() => setBusy(false));
  };
  return (
    <main className="screen signin-screen">
      <h1>Somebody wants to show you a chat</h1>
      <p className="muted">It is a chat with a coding agent on their computer. They let you in after they compared a code with you.</p>
      <form className="join-form" onSubmit={submit}>
        <label htmlFor="join-name">Your name, so they know who asks</label>
        <input id="join-name" value={name} maxLength={60} autoComplete="name" autoFocus onChange={(e) => setName(e.target.value)} />
        <button type="submit" className="btn primary lg" disabled={busy || !name.trim()}>Ask to come in</button>
      </form>
    </main>
  );
}

/** The steps of an agent between two messages: which tools, never what they did. */
function Steps({ tools }: { tools: string[] }) {
  const names = [...new Set(tools)];
  return <p className="join-steps faint small">{tools.length === 1 ? "1 step" : `${tools.length} steps`}{names.length ? `: ${names.slice(0, 4).join(", ")}${names.length > 4 ? " and more" : ""}` : ""}</p>;
}

function OneMessage({ it }: { it: Said }) {
  if (it.role === "assistant") return <div className="reply" data-event-id={it.id}><ReplyMarkdown text={it.text ?? ""} /></div>;
  const { body, files } = splitAttachmentsText(splitSideContext(it.text ?? "")?.text ?? it.text ?? "");
  return (
    <div className="bubble-wrap" data-event-id={it.id}>
      {body.trim() && <div className="bubble">{body}</div>}
      {files.length > 0 && <p className="faint small">{files.join(", ")}</p>}
    </div>
  );
}

/** Messages with the tools between them drawn together. */
function blocks(said: Said[]): ({ key: string; tools: string[] } | { key: string; it: Said })[] {
  const out: ({ key: string; tools: string[] } | { key: string; it: Said })[] = [];
  for (const it of said) {
    const last = out.at(-1);
    if (it.role !== "tool") { if (it.text?.trim()) out.push({ key: it.id, it }); }
    else if (last && "tools" in last) last.tools.push(...(it.tool ? [it.tool] : []));
    else out.push({ key: it.id, tools: it.tool ? [it.tool] : [] });
  }
  return out;
}

function Suggest({ link, chat, news }: { link: GuestLink; chat: string; news: number }) {
  const [text, setText] = useState("");
  const [list, setList] = useState<Suggestion[]>([]);
  const [problem, setProblem] = useState("");
  const [busy, setBusy] = useState(false);
  // The same id until it arrived, so a second try after a lost answer is not a second suggestion.
  const id = useRef("");
  const load = useCallback(() => {
    void link.ask("guest_suggestions", { chat }).then((it) => setList(it.suggestions), () => undefined);
  }, [link, chat]);
  useEffect(load, [load, news]);
  const send = async (event: FormEvent) => {
    event.preventDefault();
    if (busy || !text.trim()) return;
    setBusy(true);
    setProblem("");
    id.current ||= crypto.randomUUID();
    try {
      await link.ask("guest_suggest", { chat, id: id.current, text });
      id.current = "";
      setText("");
    } catch (cause) { setProblem((cause as Error).message); }
    setBusy(false);
    load();
  };
  const back = async (one: Suggestion) => {
    setProblem("");
    try { await link.ask("guest_take_back", { chat, id: one.id }); } catch (cause) { setProblem((cause as Error).message); }
    load();
  };
  const word: Record<string, string> = { waiting: "Waits for an answer", sending: "Is being sent", sent: "Sent to the agent", declined: "Declined" };
  return (
    <div className="chat-composer join-suggest">
      {list.length > 0 && <ul className="guest-list" aria-label="Your suggestions">
        {list.slice(-5).map((it) => (
          <li key={it.id} className="guest-row">
            <span className="grow"><span className="ellipsis">{it.text}</span><span className="faint small">{word[it.state] ?? "Not known"}</span></span>
            {it.state === "waiting" && <button type="button" className="btn outline sm" onClick={() => void back(it)}>Take back</button>}
          </li>
        ))}
      </ul>}
      {problem && <p className="notice" role="alert">{problem}</p>}
      {list.length === 0 && <p className="faint small">The owner decides whether the agent gets what you suggest.</p>}
      <form className="composer" onSubmit={send}>
        <textarea aria-label="Suggest a message" placeholder="Suggest a message" rows={2} maxLength={8000} value={text}
          onChange={(e) => { setText(e.target.value); id.current = ""; }}
          onKeyDown={(e) => { if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) { e.preventDefault(); e.currentTarget.form?.requestSubmit(); } }} />
        <button type="submit" className="btn primary" disabled={busy || !text.trim()}>Suggest</button>
      </form>
    </div>
  );
}

function ChatView({ link, chat, level, online, news }: { link: GuestLink; chat: GuestChat; level: string; online: boolean; news: number }) {
  const [said, setSaid] = useState<Said[] | null>(null);
  const [before, setBefore] = useState<string | null>(null);
  const [problem, setProblem] = useState("");
  const [older, setOlder] = useState(false);
  const scroller = useRef<HTMLDivElement>(null);
  const following = useRef(true);
  const reading = useRef(false);
  const again = useRef(false);

  const load = useCallback(async () => {
    if (reading.current) { again.current = true; return; }
    reading.current = true;
    try {
      do {
        again.current = false;
        const page = await link.ask("guest_chat", { chat: chat.id, limit: PAGE });
        const fresh = page.messages as Said[];
        setProblem("");
        setSaid((now) => {
          // What was read before the newest page stays, unless the two do not meet.
          const at = now && fresh.length ? now.findIndex((it) => it.id === fresh[0].id) : -1;
          if (now && at > 0) return [...now.slice(0, at), ...fresh];
          setBefore(page.more && fresh.length >= 1 ? page.before : null);
          return fresh;
        });
      } while (again.current);
    } catch (cause) {
      setProblem((cause as Error).message);
    } finally { reading.current = false; }
  }, [link, chat.id]);
  useEffect(() => { if (online) void load(); }, [load, online, news]);
  useEffect(() => {
    const timer = window.setInterval(() => { if (!document.hidden) void load(); }, AGAIN_MS);
    return () => window.clearInterval(timer);
  }, [load]);

  const earlier = async () => {
    if (older || !before) return;
    setOlder(true);
    const el = scroller.current;
    const from = el ? el.scrollHeight - el.scrollTop : 0;
    try {
      const page = await link.ask("guest_chat", { chat: chat.id, before, limit: PAGE });
      const old = page.messages as Said[];
      setSaid((now) => [...old.filter((it) => !now?.some((n) => n.id === it.id)), ...(now ?? [])]);
      setBefore(page.more ? page.before : null);
      requestAnimationFrame(() => { if (el) el.scrollTop = el.scrollHeight - from; });
    } catch (cause) { setProblem((cause as Error).message); }
    setOlder(false);
  };

  useEffect(() => {
    const el = scroller.current;
    if (el && following.current) el.scrollTop = el.scrollHeight;
  }, [said]);

  // The console's own drawing of a reply being written, asked through the guest's connection.
  const source = useMemo(() => ({
    command: ({ after, wait }: { after: number; wait: boolean }) => link.ask("guest_writing", { chat: chat.id, after, wait }),
  }) as unknown as Source, [link, chat.id]);
  const messages = useMemo(() => (said ?? []).filter((it) => it.role !== "tool").map((it) => ({ id: it.id, role: it.role, text: it.text ?? "", at: it.at }) as Message), [said]);

  return (
    <section className="panel chat join-chat" aria-label={chat.title || "Chat"}>
      <div className="chat-scroll" ref={scroller} tabIndex={0} onScroll={(e) => { const el = e.currentTarget; following.current = el.scrollHeight - el.scrollTop - el.clientHeight < 80; }}>
        <div className="join-column">
          {before && <button type="button" className="btn outline sm join-earlier" disabled={older} onClick={() => void earlier()}>{older ? "Loading..." : "Earlier messages"}</button>}
          {said === null && !problem && <p className="faint" role="status">Loading the chat...</p>}
          {said?.length === 0 && <p className="faint">No messages yet</p>}
          {blocks(said ?? []).map((b) => ("it" in b ? <OneMessage key={b.key} it={b.it} /> : <Steps key={b.key} tools={b.tools} />))}
          {said && online && <GrowingReply source={source} chat={{ id: chat.id, agent: chat.agent ?? "" } as never} messages={messages} active={chat.working} scroller={scroller} following={following} />}
          {chat.working && <p className="faint small" role="status">{agentName(chat.agent ?? "")} is working</p>}
          {problem && <p className="notice" role="alert"><span className="grow">{problem}</span><button type="button" className="btn sm" onClick={() => void load()}>Try again</button></p>}
        </div>
      </div>
      <ToLatest scroller={scroller} following={following} />
      {level === "suggest" && <Suggest link={link} chat={chat.id} news={news} />}
    </section>
  );
}

function Inside({ link, state, news }: { link: GuestLink; state: State; news: number }) {
  const [chats, setChats] = useState<GuestChat[] | null>(null);
  const [open, setOpen] = useState<string | null>(null);
  const online = state.state === "in";
  useEffect(() => {
    if (!online) return;
    void link.ask("guest_chats").then((it) => setChats(it.chats), () => undefined);
  }, [link, online, news]);
  const chat = chats?.find((it) => it.id === open) ?? chats?.[0];
  return (
    <main className="screen join-inside">
      <header className="join-head">
        <span className="grow">
          <b className="ellipsis">{chat?.title || "Chat"}</b>
          <span className="faint small">{state.level === "suggest" ? "You can read and suggest messages" : "You can read"}{state.ends_at ? `, until ${until(state.ends_at)}` : ""}</span>
        </span>
        {!online && <span className="status warn" role="status">Connection lost. Trying again...</span>}
      </header>
      {(chats?.length ?? 0) > 1 && <nav className="join-tabs" aria-label="Chats">{chats!.map((it) => (
        <button key={it.id} type="button" className="btn sm" aria-current={it.id === chat?.id ? "page" : undefined} onClick={() => setOpen(it.id)}>{it.title || "Chat"}</button>
      ))}</nav>}
      {chat && <ChatView key={chat.id} link={link} chat={chat} level={state.level ?? "view"} online={online} news={news} />}
    </main>
  );
}

export default function JoinPage() {
  const [room, setRoom] = useState<Room | null>(null);
  const [asks, setAsks] = useState<{ room: string; key: string; secret: string } | null>(null);
  const [state, setState] = useState<State>({ state: "opening" });
  const [link, setLink] = useState<GuestLink | null>(null);
  const [news, setNews] = useState(0);

  useEffect(() => {
    showThemeMode();
    applyTextSize(readTextSize());
    const read = async () => {
      const invited = parseInvitation(window.location.hash);
      if (!invited) { setState({ state: "broken" }); return; }
      // The secret leaves the address bar and the history before anything else happens.
      if (invited.secret) window.history.replaceState(null, "", `${window.location.pathname}#${invited.room}`);
      const kept = await keptRoom(invited.room) as Room | undefined;
      if (kept) setRoom(kept);
      else if (invited.secret) { setAsks(invited); setState({ state: "name" }); }
      else setState({ state: "used" });
    };
    void read();
    // A second link pasted into the same tab only changes what is behind the hash.
    const other = () => window.location.reload();
    window.addEventListener("hashchange", other);
    return () => window.removeEventListener("hashchange", other);
  }, []);

  useEffect(() => {
    if (!room) return;
    setState({ state: "connecting" });
    const made = new GuestLink({
      relay: branding.remoteRelayUrl, ...room,
      onNews: () => setNews((n) => n + 1),
      onState: (it) => {
        const next = it as State;
        if (next.state === "refused" || next.state === "ended") void forgetRoom(room.room);
        else if (room.secret && (next.state === "asking" || next.state === "in")) void secretUsed(room);
        setState(next);
      },
    });
    setLink(made);
    return () => made.close();
  }, [room]);

  const join = async (name: string) => {
    if (!asks) return;
    try { setRoom(await keepRoom(asks.room, asks.key, name, asks.secret) as Room); } catch { setState({ state: "storage" }); }
  };

  // Once in, a lost connection leaves what was read on the screen.
  const [was, setWas] = useState(false);
  useEffect(() => { if (state.state === "in") setWas(true); }, [state.state]);

  let shown;
  if (STATES[state.state]) shown = <Notice of={STATES[state.state]} />;
  else if (state.state === "name") shown = <NameForm onJoin={join} />;
  else if (link && (state.state === "in" || (state.state === "offline" && was))) shown = <Inside link={link} state={state} news={news} />;
  else if (state.state === "asking") {
    shown = (
      <main className="screen signin-screen">
        <div role="status">
          <h1>Read this code out to them</h1>
          <p className="join-code">{spokenCode(state.code ?? "")}</p>
        </div>
        <p className="muted">They see the same code and let you in. Tell it to them yourself, by voice or in a chat you both trust. Leave this page open.</p>
      </main>
    );
  } else if (state.state === "offline") shown = <Notice of={["No answer yet", "Their computer may be off or asleep, or somebody else is using this link now. This page tries again by itself."]} />;
  else shown = <main className="screen signin-screen"><p className="muted" role="status">Connecting...</p></main>;
  return <div className="gc-app-host join-page">{shown}<footer className="join-foot faint small"><Icon name="lock" size={12} /> Only you and their computer can read this.</footer></div>;
}
