// "Sign in with X" for GitHub, GitLab, Linear, Jira and Bitbucket. The sign-in runs in the
// person's browser through the noyce.dev sign-in service; this card starts it, waits for the
// browser to come back to the desktop, and shows who is connected. Pasted tokens stay available
// below it as the fallback (self-hosted servers, companies that block outside apps).

import { BrandIcon } from '../ui/BrandIcon';
import { useCallback, useEffect, useRef, useState } from 'react';
import { useKept } from '../data/kept';
import type { DesktopApi } from '../data/source';
import { desktopSpotifyBridge } from '../ui/spotify';
import { Group, Row } from './Settings';
import { useTransientNotice } from '../ui/live';
import { Toast } from '../ui/Toast';

export type ConnectionProvider = 'github' | 'gitlab' | 'linear' | 'jira' | 'bitbucket';

export interface ConnectionRecord {
  provider: string;
  method: string;
  account: { id: string; login: string; name?: string };
  site?: { url: string; cloud_id: string; name?: string };
  other_sites?: { url: string; cloud_id: string; name?: string }[];
  scopes?: string[];
  connected_at: string;
  status: 'ok' | 'needs_sign_in' | 'error' | string;
  last_error?: string;
  /** The one all of the person's computers use, kept in their account. */
  shared?: boolean;
}

interface ConnectionItem {
  provider: ConnectionProvider;
  name: string;
  connection: ConnectionRecord | null;
  /** null when the sign-in service could not be asked. */
  sign_in_available: boolean | null;
}

const POLL_MS = 1500;
const GIVE_UP_MS = 10 * 60 * 1000;

/** Who is connected, in a sentence: "octo" or "ada@example.com on acme.atlassian.net". */
export function connectedAs(record: ConnectionRecord): string {
  const who = record.account.name && record.account.name !== record.account.login
    ? `${record.account.name} (${record.account.login})`
    : record.account.login || 'your account';
  const site = record.site?.url.replace(/^https?:\/\//, '');
  return site ? `${who} on ${site}` : who;
}

async function openInBrowser(url: string) {
  const external = desktopSpotifyBridge()?.browser?.openExternal;
  if (external) await external(url);
  else window.open(url, '_blank', 'noopener,noreferrer');
}

/** Loads the connection for one provider and keeps it fresh after a sign-in or sign-out. */
export function useConnection(api: DesktopApi | null, provider: ConnectionProvider) {
  const [item, setItem] = useKept<ConnectionItem | null>(api, `connection ${provider}`, null);
  const [loadError, setLoadError] = useState('');
  const reload = useCallback(async () => {
    if (!api) return;
    try {
      const all = await api.get<{ items: ConnectionItem[] }>('connections');
      setItem(all.items.find((i) => i.provider === provider) ?? null);
      setLoadError('');
    } catch (e) {
      setLoadError(e instanceof Error && e.message ? e.message : 'the desktop did not answer');
    }
  }, [api, provider, setItem]);
  useEffect(() => { void reload(); }, [reload]);
  return { item, loadError, reload };
}

// Where the provider, not Noyce, picks the workspace or site the sign-in is for.
const WORKSPACE_HINT: Partial<Record<ConnectionProvider, string>> = {
  linear: 'Linear connects the workspace your browser is signed in to. In more than one? Pick it with the workspace switcher at the top of that page before you approve, or sign out and in again later to change it.',
  jira: 'Atlassian asks which site to use on its page; pick the one with your projects.',
  bitbucket: 'Bitbucket connects your account, so every workspace you can see is available.',
};

/** How many accounts the Noyce GitHub app is installed on, asked again while the person picks
 * repositories in the browser. null until known, or when GitHub could not be asked. */
function useGithubInstalls(api: DesktopApi, enabled: boolean) {
  const [count, setCount] = useState<number | null>(null);
  const [url, setUrl] = useState('https://github.com/apps/noyce-app/installations/new');
  const watching = useRef(0);
  const check = useCallback(async () => {
    try {
      const reply = await api.get<{ installations: number | null; install_url: string }>('connections/github/installations');
      setCount(reply.installations);
      if (reply.install_url) setUrl(reply.install_url);
      return reply.installations;
    } catch {
      return null;
    }
  }, [api]);
  useEffect(() => {
    if (!enabled) { setCount(null); return; }
    void check();
    return () => { watching.current += 1; };
  }, [enabled, check]);
  // After the install page opens, look again every few seconds for ten minutes.
  const watch = useCallback(() => {
    const ticket = ++watching.current;
    const started = Date.now();
    const tick = async () => {
      if (ticket !== watching.current || Date.now() - started > GIVE_UP_MS) return;
      const n = await check();
      if (n !== null && n > 0) return;
      window.setTimeout(() => void tick(), 3000);
    };
    window.setTimeout(() => void tick(), 3000);
  }, [check]);
  return { count, url, watch };
}

export function ConnectionSignIn({ api, provider, name, onChange, remote = false }: { api: DesktopApi; provider: ConnectionProvider; name: string; onChange?: (connected: boolean) => void; remote?: boolean }) {
  const { item, loadError, reload } = useConnection(api, provider);
  const [busy, setBusy] = useState<'' | 'start' | 'waiting' | 'out'>('');
  const [error, setError] = useState('');
  const toast = useTransientNotice();
  const [, setNotice] = toast;
  const polling = useRef(0);
  useEffect(() => () => { polling.current += 1; }, []);
  const connection = item?.connection ?? null;
  useEffect(() => { onChange?.(Boolean(connection && connection.status === 'ok')); }, [connection, onChange]);

  const signIn = async () => {
    setError(''); setNotice('');
    setBusy('start');
    let flow: { flow_id: string; url: string };
    try {
      flow = await api.post<{ flow_id: string; url: string }>(`connections/${provider}/start`);
      await openInBrowser(flow.url);
    } catch (e) {
      setBusy('');
      setError(e instanceof Error && e.message ? e.message : `Could not start the ${name} sign-in. Try again.`);
      return;
    }
    setBusy('waiting');
    const ticket = ++polling.current;
    const started = Date.now();
    while (ticket === polling.current && Date.now() - started < GIVE_UP_MS) {
      await new Promise((r) => window.setTimeout(r, POLL_MS));
      if (ticket !== polling.current) return;
      let status: { status: string; account?: string; message?: string };
      try {
        status = await api.get(`connections/flow/${encodeURIComponent(flow.flow_id)}`);
      } catch { continue; }
      if (status.status === 'done') {
        setBusy(''); setNotice(`Signed in to ${name} as ${status.account ?? 'your account'}.`);
        await reload();
        return;
      }
      if (status.status === 'failed') {
        setBusy(''); setNotice('');
        setError(status.message || `The ${name} sign-in did not finish. Try again.`);
        return;
      }
    }
    if (ticket === polling.current) {
      setBusy(''); setNotice('');
      setError(`The ${name} sign-in took too long. Press Sign in again when you are ready.`);
    }
  };

  const cancelWait = () => { polling.current += 1; setBusy(''); setNotice(''); };

  const signOut = async () => {
    setError(''); setNotice('');
    setBusy('out');
    try {
      const reply = await api.del<{ ok: boolean; note?: string | null }>(`connections/${provider}`);
      setNotice(reply.note || `Signed out of ${name}.`);
      await reload();
    } catch (e) {
      setError(e instanceof Error && e.message ? e.message : `Could not sign out of ${name}.`);
    } finally {
      setBusy('');
    }
  };

  const githubSignedIn = provider === 'github' && connection?.status === 'ok' && !remote;
  const installs = useGithubInstalls(api, githubSignedIn);

  const unavailable = item?.sign_in_available === false;
  const unreachable = item?.sign_in_available === null;
  // `error` is a renewal that did not work this time, such as without a connection: the next use tries again.
  const failed = connection?.status === 'error';
  const expired = connection && connection.status !== 'ok' && !failed;
  return (
    <Group title="Account">
      {loadError && !item && <p className="error small" role="alert">Could not load the {name} connection: {loadError}.</p>}
      {connection ? (
        <Row
          title={failed ? `Could not renew the ${name} sign-in` : expired ? `${name} needs you to sign in again` : `Signed in to ${name}`}
          desc={failed ? `${connection.last_error || `${name} did not answer.`} Noyce tries again the next time it needs it.` : expired
            ? `${connection.last_error || `${name} no longer accepts the saved sign-in.`}${remote ? ` Sign in again from Noyce on ${connection.shared ? 'one of your computers' : 'your computer'}.` : ''}`
            : `Connected as ${connectedAs(connection)}. Noyce renews the sign-in on its own.${connection.shared ? ' Your computers share it, so signing out here signs all of them out.' : ''}`}
        >
          <div className="row-actions">
            {expired && !remote && <button type="button" className="btn sm" disabled={busy !== ''} onClick={() => void signIn()}>Sign in again</button>}
            <button type="button" className="btn outline sm" disabled={busy !== ''} onClick={() => void signOut()}>{busy === 'out' ? 'Signing out...' : 'Sign out'}</button>
          </div>
        </Row>
      ) : remote ? (
        <Row
          title={`Not signed in to ${name}`}
          desc={`Sign in from Noyce on your computer. The ${name} sign-in opens a browser there and returns to it.`}
        />
      ) : (
        <Row
          title={`Sign in with ${name}`}
          desc={unavailable
            ? `Signing in to ${name} is not available yet. Use a token below instead.`
            : `Opens ${name} in your browser. Noyce gets access only to what ${name} shows you on its consent page, and you can sign out here at any time.${WORKSPACE_HINT[provider] ? ` ${WORKSPACE_HINT[provider]}` : ''}`}
        >
          {busy === 'waiting' ? (
            <button type="button" className="btn outline sm" onClick={cancelWait}>Cancel</button>
          ) : (
            <button type="button" className="btn sm" disabled={busy !== '' || unavailable} onClick={() => void signIn()}>
              {busy !== 'start' && <BrandIcon brand={provider} size={15} />}{busy === 'start' ? 'Opening...' : `Sign in with ${name}`}
            </button>
          )}
        </Row>
      )}
      {githubSignedIn && installs.count === 0 && (
        <Row title="Pick your repositories" desc="One more step: choose which repositories Noyce may use. GitHub opens in your browser, and this page notices when you are done.">
          <div className="row-actions">
            <button type="button" className="btn sm" onClick={() => { void openInBrowser(installs.url); installs.watch(); }}><BrandIcon brand="github" size={15} />Choose repositories</button>
          </div>
        </Row>
      )}
      {githubSignedIn && installs.count !== null && installs.count > 0 && (
        <p className="set-desc set-card-note">Noyce can use the repositories you chose on GitHub. <a href={installs.url} target="_blank" rel="noopener noreferrer">Change which ones</a>.</p>
      )}
      {unreachable && !connection && <p className="set-desc set-card-note">Noyce could not reach its sign-in service. Signing in may not work until your internet connection is back.</p>}
      {(busy === 'waiting' || error) && (
        <div className="set-row">
          {error ? <p className="error small" role="alert">{error}</p> : <p className="small" role="status">Finish signing in to {name} in your browser. This page updates when you are done.</p>}
        </div>
      )}
      <Toast of={toast} />
    </Group>
  );
}
