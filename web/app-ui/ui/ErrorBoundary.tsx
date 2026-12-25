// A drawing error stays where it happened. Without a boundary React takes the whole app off the
// screen, which then stays blank until it is loaded again.
import { Component, type ReactNode, useState } from 'react';
import type { Source } from '../data/source';
import { ReportProblem } from '../screens/ReportProblem';
import { Mark } from './Icon';
import { SUPPORT_EMAIL } from './report-problem';
import { errorRecord } from './screen-error';

type Where = 'app' | 'view' | 'message';

/** The same error on the same place is noted once per page, so a screen that keeps failing cannot fill the log. */
const noted = new Set<string>();

/** Writes the error to this computer's own Noyce log. Nothing leaves it, and no text of the error is written: it can quote a chat. */
function note(source: Pick<Source, 'desktop'>, where: Where, error: unknown): void {
  const record = errorRecord(where, error);
  const key = JSON.stringify(record);
  if (noted.has(key) || noted.size >= 20) return;
  noted.add(key);
  source.desktop?.post('support/screen-error', record).catch(() => undefined);
}

export class ErrorBoundary extends Component<{
  where: Where;
  source: Pick<Source, 'desktop'>;
  /** Another value (a different chat, new text) draws the children again. */
  resetKey?: unknown;
  children: ReactNode;
  fallback: ReactNode | ((retry: () => void) => ReactNode);
}, { failed: boolean; key: unknown }> {
  state = { failed: false, key: this.props.resetKey };

  static getDerivedStateFromError() { return { failed: true }; }

  static getDerivedStateFromProps(props: { resetKey?: unknown }, state: { failed: boolean; key: unknown }) {
    return props.resetKey === state.key ? null : { failed: false, key: props.resetKey };
  }

  componentDidCatch(error: unknown) { note(this.props.source, this.props.where, error); }

  render() {
    if (!this.state.failed) return this.props.children;
    const { fallback } = this.props;
    return typeof fallback === 'function' ? fallback(() => this.setState({ failed: false })) : fallback;
  }
}

const reload = () => window.location.reload();
const mail = <a className="btn" href={`mailto:${SUPPORT_EMAIL}`}>Report a problem</a>;

/** The whole app failed: nothing of it can be used here, so the report form comes with the message. */
function AppFailed({ source }: { source: Pick<Source, 'desktop'> }) {
  const [reporting, setReporting] = useState(false);
  if (reporting && source.desktop) {
    return (
      <div className="app"><main className="page">
        <h1>Report a problem</h1>
        <ErrorBoundary where="app" source={source} fallback={<p role="alert">The report form cannot be shown. Write to {SUPPORT_EMAIL}.</p>}>
          <ReportProblem api={source.desktop} />
        </ErrorBoundary>
        <button type="button" className="btn" onClick={reload}>Reload Noyce</button>
      </main></div>
    );
  }
  return (
    <div className="app signin-screen" role="alert">
      <Mark size={48} />
      <h1>Noyce could not show this screen</h1>
      <p className="set-desc">Your agents keep running and your chats are safe. Reload to go on.</p>
      <div className="row">
        <button type="button" className="btn primary" onClick={reload}>Reload</button>
        {source.desktop ? <button type="button" className="btn" onClick={() => setReporting(true)}>Report a problem</button> : mail}
      </div>
    </div>
  );
}

export function AppBoundary({ source, children }: { source: Source; children: ReactNode }) {
  return <ErrorBoundary where="app" source={source} fallback={<AppFailed source={source} />}>{children}</ErrorBoundary>;
}

/** The screen beside the sidebar. Opening another one, or Try again, draws it anew. */
export function ViewBoundary({ source, resetKey, onReport, children }: { source: Source; resetKey: string; onReport: () => void; children: ReactNode }) {
  return (
    <ErrorBoundary where="view" source={source} resetKey={resetKey} fallback={(retry) => (
      <main className="panel empty" style={{ flex: 1 }}>
        <div className="gone-state" role="alert">
          <p>Noyce could not show this screen.</p>
          <p className="faint small">Your agents keep running and your chats are safe. Try again, or open something else.</p>
          <div className="row">
            <button type="button" className="btn primary" onClick={retry}>Try again</button>
            <button type="button" className="btn" onClick={reload}>Reload</button>
            {source.desktop ? <button type="button" className="btn" onClick={onReport}>Report a problem</button> : mail}
          </div>
        </div>
      </main>
    )}>{children}</ErrorBoundary>
  );
}

/** One message or group of steps. Its words still show, as plain text. */
export function MessageBoundary({ source, text, children }: { source: Source; text: string; children: ReactNode }) {
  return (
    <ErrorBoundary where="message" source={source} resetKey={text} fallback={
      <div className="inline-ask" role="note">
        <span className="grow">This message could not be shown as usual.</span>
        {text && <pre className="ask-detail" tabIndex={0} aria-label="The message as plain text">{text}</pre>}
      </div>
    }>{children}</ErrorBoundary>
  );
}
