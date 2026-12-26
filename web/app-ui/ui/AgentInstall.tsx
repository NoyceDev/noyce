// Installs or updates an agent from the app. It shows the exact command and where it runs, asks
// first, then types it into a terminal the person watches (crates/daemon/src/agent_terminal.rs).
import { useEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import type { Source } from '../data/source';
import { XTermView } from '../screens/ChatTools';
import { Confirm } from './Confirm';
import { useFocusTrap } from './focus-trap';

export type InstallKind = 'install' | 'update' | 'reinstall';

const VERB: Record<InstallKind, string> = { install: 'Install', update: 'Update', reinstall: 'Reinstall' };

/** The question before an install, the same words here, in WSL and on an SSH machine. */
export function InstallQuestion({ kind, name, command, place, error, onCancel, onConfirm }: { kind: InstallKind; name: string; command: string; place: string; error?: string; onCancel: () => void; onConfirm: () => void | Promise<unknown> }) {
  return (
    <Confirm title={`${VERB[kind]} ${name}?`} tone="primary" action={VERB[kind]} busyAction="Opening..." onCancel={onCancel} onConfirm={onConfirm}
      body={`Noyce opens a terminal ${place} and runs this command there. It downloads ${name} from its maker. Noyce does not ask for administrator rights.`}>
      <code className="install-command">{command}</code>
      {error && <p className="error small" role="alert">{error}</p>}
    </Confirm>
  );
}

function InstallTerminal({ source, kind, name, command, terminalId, onCheck, onClose }: { source: Source; kind: InstallKind; name: string; command: string; terminalId: string; onCheck: () => void; onClose: () => void }) {
  const box = useRef<HTMLDivElement>(null);
  const close = useRef<HTMLButtonElement>(null);
  useFocusTrap(box);
  // The agent shows up by itself once it is there; nobody has to restart or press Refresh.
  const check = useRef(onCheck);
  check.current = onCheck;
  useEffect(() => {
    const before = document.activeElement as HTMLElement | null;
    close.current?.focus();
    const timer = window.setInterval(() => check.current(), 8000);
    return () => {
      window.clearInterval(timer);
      if (before?.isConnected) before.focus({ preventScroll: true });
    };
  }, []);
  return createPortal(
    <div className="modal-backdrop">
      <div ref={box} className="modal install-terminal" role="dialog" aria-modal="true" aria-labelledby="install-title">
        <h2 id="install-title">{VERB[kind]} {name}</h2>
        <code className="install-command">{command}</code>
        <div className="machine-terminal" aria-label={`Terminal for ${name}`}><XTermView source={source} terminalId={terminalId} /></div>
        <p className="faint small">When the command has finished, select Done. That closes this terminal and anything still running in it.</p>
        <div className="confirm-actions">
          <button type="button" ref={close} className="btn primary lg" onClick={onClose}>Done</button>
        </div>
      </div>
    </div>, document.body
  );
}

/** One agent to install or update, on this computer or in `distro`. */
export type InstallRequest = {
  /** Any id Noyce knows the agent by. */
  agent: string;
  name: string;
  command: string;
  kind?: InstallKind;
  distro?: string | null;
  /** Looks for the agent again. */
  onChanged: () => void;
};

let ask: ((request: InstallRequest) => void) | null = null;

/** The button. The question and the terminal live in `InstallHost`, so they stay when the row or menu with the button goes. */
export function InstallButton({ role, onAsk, ...request }: InstallRequest & { role?: 'menuitem'; /** Closes the menu the button is in. */ onAsk?: () => void }) {
  const verb = VERB[request.kind ?? 'install'];
  return <button type="button" role={role} className="btn sm outline install-button" aria-label={`${verb} ${request.name}`} onClick={() => { onAsk?.(); ask?.(request); }}>{verb}</button>;
}

/** Mounted once in the app. */
export function InstallHost({ source }: { source: Source }) {
  const [request, setRequest] = useState<InstallRequest | null>(null);
  const [state, setState] = useState<{ step: 'ask' | 'opening' | 'failed' } | { step: 'open'; terminal: string }>({ step: 'ask' });
  const [error, setError] = useState('');
  useEffect(() => {
    ask = (next) => { setRequest(next); setState({ step: 'ask' }); setError(''); };
    return () => { ask = null; };
  }, []);
  if (!request) return null;
  const { agent, name, command, distro, kind = 'install', onChanged } = request;
  if (state.step === 'open') {
    const { terminal } = state;
    return <InstallTerminal source={source} kind={kind} name={name} command={command} terminalId={terminal} onCheck={onChanged} onClose={() => {
      setRequest(null);
      source.command({ type: 'agent_terminal_close', terminal_id: terminal }, 'agent_terminal_closed', 20000).catch(() => undefined).finally(onChanged);
    }} />;
  }
  const run = () => {
    setState({ step: 'opening' });
    setError('');
    return source.command({ type: 'agent_terminal', agent, command, ...(distro ? { distro } : {}) }, 'agent_terminal', 45000)
      .then((reply) => setState({ step: 'open', terminal: String(reply.terminal_id) }))
      .catch((e: Error) => { setState({ step: 'failed' }); setError(e.message || 'Noyce could not open a terminal. Copy the command and run it in your own.'); });
  };
  return <InstallQuestion kind={kind} name={name} command={command} place={distro ? `in ${distro}` : 'on this computer'} error={error} onCancel={() => setRequest(null)} onConfirm={run} />;
}
