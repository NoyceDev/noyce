import { useEffect, useMemo, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { clickedDialogBackdrop } from './dismiss';
import type { Change, ProofSummary, Source } from '../data/source';
import {
  buildSideBySideRows,
  formatReviewFeedback,
  parseUnifiedPatch,
  patchRevision,
  type DiffComment,
  type DiffSide,
} from './diff-review';
import { Icon } from './Icon';
import { formatProofSummary, ProofSection } from './ProofSection';

interface DraftAnchor {
  side: DiffSide;
  line: number;
  hunkFingerprint: string;
  endLine?: number;
}

export function DiffView({
  change,
  changes,
  onSelectChange,
  source,
  sessionId,
  width,
  onClose,
  onSendFeedback,
  layoutControl,
}: {
  change: Change;
  changes?: Change[];
  onSelectChange?: (c: Change) => void;
  source: Source;
  sessionId: string;
  width: number;
  onClose: () => void;
  onSendFeedback?: (feedback: string, id: string) => Promise<boolean>;
  layoutControl?: React.ReactNode;
}) {
  const [mode, setMode] = useState<'inline' | 'split'>('inline');
  const [comments, setComments] = useState<DiffComment[]>([]);
  const [draftAnchor, setDraftAnchor] = useState<DraftAnchor | null>(null);
  const [editing, setEditing] = useState<DiffComment | null>(null);
  const [draftBody, setDraftBody] = useState('');
  const [previewFeedback, setPreviewFeedback] = useState(false);
  const [sending, setSending] = useState(false);
  const [sent, setSent] = useState(false);
  const [saving, setSaving] = useState(false);
  const [ready, setReady] = useState(false);
  const [error, setError] = useState('');
  const editor = useRef<HTMLDialogElement>(null);
  const drag = useRef<DraftAnchor | null>(null);
  const rangeOpened = useRef(false);
  const [proofSummary, setProofSummary] = useState<ProofSummary | null>(null);
  const [showProof, setShowProof] = useState(false);

  useEffect(() => {
    let alive = true;
    void source.command({ type: 'review_drafts', session_id: sessionId }, 'review_drafts').then((reply) => {
      if (!alive) return;
      setComments(reply.comments as DiffComment[]);
      setReady(true);
    }).catch((cause: Error) => {
      if (alive) setError('Could not load review comments. ' + cause.message + ' Reopen the diff to retry.');
    });
    return () => { alive = false; };
  }, [source, sessionId]);

  useEffect(() => { if (draftAnchor) editor.current?.showModal(); }, [draftAnchor]);

  useEffect(() => {
    if (!source?.proofList || !sessionId) return;
    let cancelled = false;
    source
      .proofList(sessionId)
      .then((res) => {
        if (!cancelled) setProofSummary(res.summary);
      })
      .catch(() => {
        // Non-fatal: proof section surfaces detailed errors when opened
      });
    return () => {
      cancelled = true;
    };
  }, [source, sessionId]);

  const updateComments = async (next: DiffComment[]) => {
    setSaving(true);
    setError('');
    try {
      await source.command({ type: 'review_drafts', session_id: sessionId, expected: comments, comments: next }, 'review_drafts');
      setComments(next);
      return true;
    } catch (cause) {
      setError('Could not save review comments. ' + (cause instanceof Error ? cause.message : 'The store did not respond.') + ' Reopen the diff to reload saved comments.');
      return false;
    } finally {
      setSaving(false);
    }
  };

  const rows = useMemo(() => parseUnifiedPatch(change.patch || ''), [change.patch]);
  const sbsRows = useMemo(() => (mode === 'split' ? buildSideBySideRows(rows) : []), [mode, rows]);
  const baseRevision = useMemo(() => patchRevision(change.patch || ''), [change.patch]);

  const staleIds = useMemo(() => {
    const ids = new Set<string>();
    for (const c of comments) {
      const patch = c.file === change.file ? change.patch : changes?.find((file) => file.file === c.file)?.patch;
      if (patch && patchRevision(patch) !== c.baseRevision) ids.add(c.id);
    }
    return ids;
  }, [comments, changes, change]);


  const list = changes && changes.length > 0 ? changes : [change];
  const currentIndex = list.findIndex((c) => c.file === change.file);
  const hasPrev = currentIndex > 0;
  const hasNext = currentIndex >= 0 && currentIndex < list.length - 1;

  const openDraft = (anchor: DraftAnchor, comment: DiffComment | null = null) => {
    if (!ready || sending || saving || sent) return;
    setEditing(comment);
    setDraftBody(comment?.body ?? '');
    setDraftAnchor(anchor);
  };

  const cancelDraft = () => setDraftAnchor(null);

  const saveComment = async () => {
    if (!draftAnchor || !draftBody.trim() || saving) return;
    const { side, line, endLine, hunkFingerprint } = draftAnchor;
    const quote = rows.filter((row) => {
      const number = side === 'old' ? row.oldLine : row.newLine;
      return number != null && number >= line && number <= (endLine ?? line);
    }).map((row) => row.text).join('\n');
    const next: DiffComment = {
      ...(editing ?? {
        id: crypto.randomUUID(), file: change.file, side, line, endLine,
        baseRevision, hunkFingerprint, quote, createdAt: new Date().toISOString(),
      }),
      body: draftBody.trim(),
    };
    if (await updateComments(editing ? comments.map((c) => c.id === next.id ? next : c) : [...comments, next])) cancelDraft();
  };

  const feedbackText = formatReviewFeedback(comments, staleIds);

  const sendFeedback = async () => {
    if (!onSendFeedback || !feedbackText || sending || saving) return;
    setSending(true);
    setError('');
    try {
      const snapshot = new TextEncoder().encode(JSON.stringify(comments.map((comment) => [
        comment.id, comment.file, comment.side, comment.line, comment.endLine, comment.quote, comment.body,
      ])));
      const digest = new Uint8Array(await crypto.subtle.digest('SHA-256', snapshot));
      const id = 'review-' + Array.from(digest.slice(0, 16), (byte) => byte.toString(16).padStart(2, '0')).join('');
      if (!sent && !await onSendFeedback(feedbackText, id)) {
        setError('Could not send review comments because the session did not accept the prompt. Check the session error and retry.');
        return;
      }
      setSent(true);
      if (await updateComments([])) setSent(false);
    } catch (cause) {
      setError('Could not send review comments. ' + (cause instanceof Error ? cause.message : 'The session did not respond.') + ' Check the session before retrying.');
    } finally {
      setSending(false);
    }
  };

  const lineButton = (side: DiffSide, line: number | null, hunkFingerprint: string, label: string | number) => {
    if (line == null) return <span className="diff-ln" />;
    const anchor = { side, line, hunkFingerprint };
    return <button type="button" className="diff-ln-btn" aria-label={'Comment on ' + side + ' line ' + line}
      data-review-line={line} data-review-side={side} data-review-hunk={hunkFingerprint}
      disabled={!ready || saving || sending || sent}
      onPointerDown={(e) => {
        rangeOpened.current = false;
        if (e.pointerType !== 'mouse' || e.button !== 0) return;
        drag.current = anchor;
        e.currentTarget.setPointerCapture(e.pointerId);
      }}
      onPointerCancel={() => { drag.current = null; }}
      onPointerUp={(e) => {
        const start = drag.current;
        drag.current = null;
        const end = document.elementFromPoint(e.clientX, e.clientY)?.closest<HTMLElement>('[data-review-line]')?.dataset;
        if (!start || end?.reviewSide !== side || end.reviewHunk !== hunkFingerprint) return;
        const last = Number(end.reviewLine);
        if (last === line) return;
        rangeOpened.current = true;
        openDraft({ ...anchor, line: Math.min(line, last), endLine: Math.max(line, last) });
      }}
      onClick={() => {
        if (!rangeOpened.current) openDraft(anchor);
        rangeOpened.current = false;
      }}
      onKeyDown={(e) => { if (e.key.toLowerCase() === 'c' && !e.ctrlKey && !e.metaKey && !e.altKey) { e.preventDefault(); openDraft(anchor); } }}
    >{label}</button>;
  };

  return (
    <section className="panel diff-pane" style={{ width }} aria-label={`Changes in ${change.file}`}>
      <header className="diff-head">
        {layoutControl}
        <span className="grow ellipsis" title={change.git?.oldPath ? `${change.git.oldPath} -> ${change.file}` : change.file}>
          <b>{change.file.split('/').pop()}</b>{' '}
          <span className="faint">
            {change.git?.oldPath ? `${change.git.oldPath} -> ${change.file}` : change.file}
          </span>
        </span>
        {list.length > 1 && onSelectChange && (
          <div className="diff-nav" role="group" aria-label="Changed files navigation">
            <button type="button" className="icon-btn" aria-label="Previous changed file" disabled={!hasPrev} onClick={() => hasPrev && onSelectChange(list[currentIndex - 1])}>
              <Icon name="back" size={14} />
            </button>
            <span className="meta">{currentIndex + 1}/{list.length}</span>
            <button type="button" className="icon-btn" aria-label="Next changed file" disabled={!hasNext} onClick={() => hasNext && onSelectChange(list[currentIndex + 1])}>
              <Icon name="chevronRight" size={14} />
            </button>
          </div>
        )}
        <div className="diff-mode" role="group" aria-label="Diff layout">
          <button type="button" className="btn sm" aria-pressed={mode === 'inline'} onClick={() => setMode('inline')}>Inline</button>
          <button type="button" className="btn sm" aria-pressed={mode === 'split'} onClick={() => setMode('split')}>Side by side</button>
        </div>
        <span className="add">+{change.added}</span>
        <span className="del">-{change.removed}</span>
        {source?.proofList && sessionId && (
          <button
            type="button"
            className={`btn sm proof-diff-trigger${proofSummary && proofSummary.needs_work > 0 ? ' is-warn' : ''}`}
            aria-expanded={showProof}
            onClick={() => setShowProof((v) => !v)}
          >
            Proof: {formatProofSummary(proofSummary)}
          </button>
        )}
        <button type="button" className="icon-btn" aria-label="Close diff" onClick={onClose}><Icon name="close" size={16} /></button>
      </header>

      {showProof && source && sessionId && (
        <div className="proof-sheet-wrap" role="region" aria-label="Diff proof attachments">
          <ProofSection
            source={source}
            sessionId={sessionId}
            onSummaryChange={setProofSummary}
            onClose={() => setShowProof(false)}
          />
        </div>
      )}

      {comments.length > 0 && (
        <div className="diff-feedback-bar">
          <span className="grow small">
            <b>{comments.length}</b> review {comments.length === 1 ? 'comment' : 'comments'}
            {staleIds.size > 0 && ` · ${staleIds.size} stale`}
          </span>
          <button type="button" className="btn sm" aria-expanded={previewFeedback} onClick={() => setPreviewFeedback((v) => !v)}>
            {previewFeedback ? 'Hide preview' : 'Preview feedback'}
          </button>
          {onSendFeedback && (
            <button type="button" className="btn primary sm" disabled={sending || saving} onClick={() => void sendFeedback()}>
              {sending ? 'Sending...' : sent ? 'Clear sent comments' : 'Send to agent'}
            </button>
          )}
        </div>
      )}

      {previewFeedback && feedbackText && (
        <pre className="diff-feedback-preview" aria-label="Feedback preview">{feedbackText}</pre>
      )}

      {error && !draftAnchor && <p className="diff-feedback-bar" role="alert">{error}</p>}
      {comments.length > 0 && <ul className="diff-pending" aria-label="Pending review comments">
        {comments.map((comment) => <li key={comment.id} className="diff-comment">
          <div className="diff-comment-meta">
            <b className="grow">{comment.file} · {comment.side} {comment.line}{comment.endLine ? '–' + comment.endLine : ''}</b>
            {staleIds.has(comment.id) && <span className="diff-stale-badge">Stale</span>}
            <button type="button" className="btn sm" disabled={saving || sending || sent} onClick={() => openDraft(comment, comment)}>Edit</button>
            <button type="button" className="btn ghost sm" disabled={saving || sending || sent} onClick={() => void updateComments(comments.filter((c) => c.id !== comment.id))}>Delete</button>
          </div>
          <p className="diff-comment-body">{comment.body}</p>
        </li>)}
      </ul>}
      {draftAnchor && createPortal(
        <dialog ref={editor} className="modal flow-sheet review-comment-sheet" aria-labelledby="review-comment-title" onCancel={(e) => { e.preventDefault(); if (!saving) cancelDraft(); }}
          onClick={(event) => { if (!saving && clickedDialogBackdrop(event)) cancelDraft(); }}>
          <header className="modal-head"><h2 id="review-comment-title">{editing ? 'Edit review comment' : 'Add review comment'}</h2></header>
          <form className="st-subpanel diff-comment-form" onSubmit={(e) => { e.preventDefault(); void saveComment(); }}>
            <p className="small">{editing?.file ?? change.file} · {draftAnchor.side} {draftAnchor.line}{draftAnchor.endLine ? '–' + draftAnchor.endLine : ''}</p>
            <label htmlFor="diff-comment-input">Review comment</label>
            <textarea id="diff-comment-input" autoFocus rows={3} maxLength={4000} value={draftBody} onChange={(e) => setDraftBody(e.target.value)} />
            {error && <p role="alert">{error}</p>}
            <div className="row-actions">
              <button type="button" className="btn sm" disabled={saving} onClick={cancelDraft}>Cancel</button>
              <button type="submit" className="btn primary sm" disabled={saving || !draftBody.trim()}>Save comment</button>
            </div>
          </form>
        </dialog>, document.body,
      )}
      <div className="diff-body">
        {change.git?.binary ? (
          <p className="ov-empty" style={{ padding: 16 }}>Binary file changed — line diff is unavailable.</p>
        ) : rows.length === 0 ? (
          <p className="ov-empty" style={{ padding: 16 }}>Diff is unavailable or too large to display inline.</p>
        ) : mode === 'inline' ? (
          <div className="diff-lines">
            {rows.map((row, idx) => (
              <div key={idx}>
                {row.type === 'hunk' ? (
                  <div className="diff-row hunk">
                    <span className="diff-ln" aria-hidden="true" />
                    <span className="diff-ln" aria-hidden="true" />
                    <span className="diff-code">{row.text}</span>
                  </div>
                ) : (
                  <div className={`diff-row ${row.type === 'add' ? 'ins' : row.type === 'del' ? 'rem' : ''}`}>
                    {lineButton(row.type === 'del' ? 'old' : 'new', row.type === 'del' ? row.oldLine : row.newLine, row.hunkFingerprint, (row.oldLine ?? '') + ' / ' + (row.newLine ?? ''))}
                    <span className="diff-code">{row.type === 'add' ? `+${row.text}` : row.type === 'del' ? `-${row.text}` : ` ${row.text}`}</span>
                  </div>
                )}
              </div>
            ))}
          </div>
        ) : (
          <div className="diff-sbs" role="region" aria-label="Side-by-side diff">
            {sbsRows.map((pair, idx) => (
              <div key={idx}>
                {pair.hunk ? (
                  <div className="diff-sbs-hunk">{pair.hunk.text}</div>
                ) : (
                  <div className="diff-sbs-row">
                    <div className={`diff-sbs-cell ${pair.left?.kind === 'del' ? 'rem' : ''}`}>
                      {pair.left && (
                        <>
                          {lineButton('old', pair.left.line, pair.left.hunkFingerprint, pair.left.line ?? '')}
                          <span className="diff-code">{pair.left.text}</span>
                        </>
                      )}
                    </div>
                    <div className={`diff-sbs-cell ${pair.right?.kind === 'add' ? 'ins' : ''}`}>
                      {pair.right && (
                        <>
                          {lineButton('new', pair.right.line, pair.right.hunkFingerprint, pair.right.line ?? '')}
                          <span className="diff-code">{pair.right.text}</span>
                        </>
                      )}
                    </div>
                  </div>
                )}
              </div>
            ))}
          </div>
        )}
      </div>
    </section>
  );
}
