// Settings > Agents > "Use a long-lived Claude token for every Claude run in Noyce". The token goes to the
// desktop once and lives in the system's secure storage; this screen only ever learns whether
// one is saved and its last four characters.
import { useCallback, useEffect, useId, useState } from 'react';
import type { DesktopApi } from '../data/source';
import { Confirm } from '../ui/Confirm';
import { CopyButton } from '../ui/Copy';
import { PasswordInput } from '../ui/PasswordInput';
import { SkRows } from '../ui/Skeleton';
import { reason } from '../ui/format';
import { SETUP_COMMAND, savedLabel, statusLabel, testLine, tokenProblem, when, type ClaudeTokenState } from '../ui/claude-token';
import { Group, Row, Switch } from './Settings';

const PATH = 'settings/claude-token';

export function ClaudeTokenSettings({ api }: { api: DesktopApi }) {
  const uid = useId();
  const [state, setState] = useState<ClaudeTokenState | null>(null);
  const [loadError, setLoadError] = useState('');
  const [token, setToken] = useState('');
  const [busy, setBusy] = useState<'' | 'save' | 'test' | 'remove' | 'switch'>('');
  const [error, setError] = useState('');
  const [notice, setNotice] = useState('');
  const [confirming, setConfirming] = useState(false);

  const load = useCallback(() => {
    setLoadError('');
    api.get<ClaudeTokenState>(PATH).then(setState).catch((e: unknown) => {
      setLoadError(`Could not load the Claude token setting: ${reason(e, 'the desktop did not answer')}. Reopen Settings to try again.`);
    });
  }, [api]);
  useEffect(load, [load]);

  const run = async (kind: typeof busy, work: () => Promise<ClaudeTokenState>, done?: (next: ClaudeTokenState) => string) => {
    setBusy(kind); setError(''); setNotice('');
    try {
      const next = await work();
      setState(next);
      if (done) setNotice(done(next));
    } catch (e) {
      setError(`${reason(e, 'the desktop did not answer')}`);
      load();
    } finally {
      setBusy('');
    }
  };

  const save = () => {
    const problem = tokenProblem(token);
    if (problem) { setError(problem); setNotice(''); return; }
    void run('save', () => api.post<ClaudeTokenState>(PATH, { token: token.trim() }), (next) => {
      setToken('');
      return next.enabled
        ? 'Token saved. Claude Code runs Noyce starts from now on use it. Choose Test to check it.'
        : 'Token saved. Turn on the switch above to use it, then choose Test to check it.';
    });
  };

  const test = () => {
    const unsaved = token.trim();
    if (unsaved) {
      const problem = tokenProblem(unsaved);
      if (problem) { setError(problem); setNotice(''); return; }
    }
    void run('test', () => api.post<ClaudeTokenState>(`${PATH}/test`, unsaved ? { token: unsaved } : {}));
  };

  if (!state) {
    return (
      <Group title="Long-lived Claude token">
        {loadError ? <div className="set-row"><p className="error" role="alert">{loadError}</p></div> : <SkRows n={2} />}
      </Group>
    );
  }

  const status = statusLabel(state);
  // The result of a test of a pasted, unsaved token; the saved token's last test otherwise.
  const shown = state.result ?? state.last_test;
  const testing = busy === 'test';

  return (
    <div data-testid="claude-token-section" style={{ display: 'contents' }}>
    <Group title="Long-lived Claude token">
      <Row
        title="Use a long-lived Claude token for every Claude run in Noyce"
        desc={<>
          <span className="desc-line">Runs Noyce starts in the background refresh the Claude sign-in they share with your terminal, and that can log the Claude CLI out. A long-lived token never refreshes, so it avoids this.</span>
          <span className="desc-line" data-testid="claude-token-unattended">It also keeps bots, scheduled tasks and automations running when your normal Claude sign-in lapses (&ldquo;Login expired&rdquo;). It can start runs but cannot show exact limits.</span>
          <span className="desc-line">To get one, run this command in a terminal and paste the token it prints into the Token field below.</span>
          <span className="setup-cmd"><span className="setup-cmd-line"><code>{SETUP_COMMAND}</code><CopyButton text={SETUP_COMMAND} label={`Copy ${SETUP_COMMAND}`} /></span></span>
          <span className="desc-line">When on, every Claude Code process Noyce starts uses it, including chats in Noyce&apos;s terminals. Claude outside Noyce keeps your normal sign-in, and nothing in your Claude folder or shell changes.</span>
          {state.macos && <span className="desc-line" data-testid="claude-token-macos">On macOS this starts off. Claude Code has been reported to remove its Keychain sign-in when a process that was given this token exits, which would sign out Claude outside Noyce. Turn it on only if every Claude you use runs from Noyce.</span>}
        </>}
      >
        <span className={`status ${status.tone}`}>{status.text}</span>
        <Switch
          label="Use a long-lived Claude token for every Claude run in Noyce"
          on={state.enabled}
          disabled={!state.configured || busy !== ''}
          onChange={(on) => void run('switch', () => api.post<ClaudeTokenState>(PATH, { enabled: on }), () => (on ? 'Turned on. Claude Code runs Noyce starts from now on use the token.' : 'Turned off. Claude Code runs Noyce starts from now on use your normal sign-in.'))}
        />
      </Row>
      <Row
        title="Token"
        desc={<span id={`${uid}-hint`}>{state.configured ? `${savedLabel(state)}. It is kept in your system's secure storage and never shown again. Paste a new one to replace it.` : 'Kept in your system’s secure storage, never in Noyce’s settings or logs.'}</span>}
      >
        <form className="row-actions" style={{ flexWrap: 'wrap', gap: 8, width: '100%', maxWidth: 420 }} onSubmit={(e) => { e.preventDefault(); save(); }}>
          <div style={{ width: '100%' }}>
            <PasswordInput
              id={`${uid}-token`}
              aria-label="Long-lived Claude token"
              aria-describedby={`${uid}-hint`}
              value={token}
              onChange={(e) => setToken(e.target.value)}
              placeholder={state.configured ? savedLabel(state) : 'Paste the token from claude setup-token'}
              autoComplete="off"
              spellCheck={false}
            />
          </div>
          <button type="submit" className="btn primary sm" disabled={busy !== '' || !token.trim()}>{busy === 'save' ? 'Saving...' : 'Save'}</button>
          <button type="button" className="btn sm" disabled={busy !== '' || (!token.trim() && !state.configured)} onClick={test}>{testing ? 'Testing...' : 'Test'}</button>
          {state.configured && <button type="button" className="btn sm" disabled={busy !== ''} onClick={() => setConfirming(true)}>Remove</button>}
        </form>
      </Row>
      {(state.failing || shown || error || notice || state.store_error || testing) && (
        <div className="set-row">
          <div className="grow">
            {testing && <p className="set-desc" role="status">Testing with a short Claude Code request. This can take up to a minute.</p>}
            {state.failing && (
              <p className="error" role="alert" data-testid="claude-token-failing">
                Not working since {when(state.failing.at)}. {state.failing.reason} Run <code>{SETUP_COMMAND}</code> again, paste the new token and choose Save.
              </p>
            )}
            {!testing && shown && (
              <p className={shown.ok ? 'set-desc' : 'error'} role={shown.ok ? 'status' : 'alert'} data-testid="claude-token-test">
                {state.result && token.trim() ? 'Pasted token: ' : ''}{testLine(shown)}
              </p>
            )}
            {state.store_error && <p className="error" role="alert">{state.store_error}</p>}
            {error && <p className="error" role="alert">{error}</p>}
            {notice && <p className="set-desc" role="status">{notice}</p>}
          </div>
        </div>
      )}
      {confirming && (
        <Confirm
          title="Remove the Claude token?"
          body="It is deleted from your system's secure storage. Claude Code runs Noyce starts from now on use your normal sign-in. Runs already going keep the token until they end."
          action="Remove"
          onConfirm={() => run('remove', () => api.del<ClaudeTokenState>(PATH), () => 'Token removed. Claude Code runs Noyce starts from now on use your normal sign-in.').finally(() => setConfirming(false))}
          onCancel={() => setConfirming(false)}
        />
      )}
    </Group>
    </div>
  );
}
