import { useEffect, useMemo, useState } from 'react';
import type { Change } from '../data/source';
import {
  buildSideBySideRows,
  formatReviewFeedback,
  isCommentStale,
  loadDiffComments,
  parseUnifiedPatch,
  patchRevision,
  saveDiffComments,
  type DiffComment,
  type DiffSide,
} from './diff-review';
import { Icon } from './Icon';

interface DraftAnchor {
  side: DiffSide;
  line: number;
  hunkFingerprint: string;
}

export function DiffView({
  change,
  changes,
  onSelectChange,
  storageKey,
  width,
  onClose,
  onSendFeedback,
  layoutControl,
}: {
  change: Change;
  changes?: Change[];
  onSelectChange?: (c: Change) => void;
  storageKey: string;
  width: number;
  onClose: () => void;
  onSendFeedback?: (feedback: string) => Promise<boolean>;
  layoutControl?: React.ReactNode;
}) {
  const [mode, setMode] = useState<'inline' | 'split'>('inline');
  const [comments, setComments] = useState<DiffComment[]>(() => loadDiffComments(storageKey));
  const [draftAnchor, setDraftAnchor] = useState<DraftAnchor | null>(null);
  const [draftBody, setDraftBody] = useState('');
  const [previewFeedback, setPreviewFeedback] = useState(false);
  const [sentOnce, setSentOnce] = useState(false);
  const [sending, setSending] = useState(false);

  useEffect(() => {
    setComments(loadDiffComments(storageKey));
  }, [storageKey]);

  const updateComments = (next: DiffComment[]) => {
    setComments(next);
    saveDiffComments(storageKey, next);
  };

  const rows = useMemo(() => parseUnifiedPatch(change.patch || ''), [change.patch]);
  const sbsRows = useMemo(() => (mode === 'split' ? buildSideBySideRows(rows) : []), [mode, rows]);
  const baseRevision = useMemo(() => patchRevision(change.patch || ''), [change.patch]);

  const fileComments = useMemo(
    () => comments.filter((c) => c.file === change.file),
    [comments, change.file],
  );
  const staleIds = useMemo(() => {
    const ids = new Set<string>();
    for (const c of fileComments) {
      if (isCommentStale(c, rows, baseRevision)) ids.add(c.id);
    }
    return ids;
  }, [fileComments, rows, baseRevision]);

  const list = changes && changes.length > 0 ? changes : [change];
  const currentIndex = list.findIndex((c) => c.file === change.file);
  const hasPrev = currentIndex > 0;
  const hasNext = currentIndex >= 0 && currentIndex < list.length - 1;

  const saveComment = () => {
    if (!draftAnchor || !draftBody.trim()) return;
    const next: DiffComment = {
      id: `dc-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 6)}`,
      file: change.file,
      side: draftAnchor.side,
      line: draftAnchor.line,
      baseRevision,
      hunkFingerprint: draftAnchor.hunkFingerprint,
      body: draftBody.trim(),
      createdAt: new Date().toISOString(),
    };
    updateComments([...comments, next]);
    setDraftAnchor(null);
    setDraftBody('');
  };

  const feedbackText = useMemo(
    () => formatReviewFeedback(comments, staleIds),
    [comments, staleIds],
  );

  const sendFeedback = async () => {
    if (!onSendFeedback || !feedbackText || sending) return;
    setSending(true);
    try {
      const ok = await onSendFeedback(feedbackText);
      if (ok) setSentOnce(true);
    } finally {
      setSending(false);
    }
  };

  const renderCommentsFor = (side: DiffSide, line: number | null) => {
    if (line == null) return null;
    const matched = fileComments.filter((c) => c.side === side && c.line === line);
    const isDrafting = draftAnchor?.side === side && draftAnchor?.line === line;
    if (matched.length === 0 && !isDrafting) return null;
    return (
      <div className="diff-comment-slot">
        {matched.map((c) => (
          <div key={c.id} className="diff-comment">
            <div className="diff-comment-meta">
              <span>{c.side}:{c.line}</span>
              {staleIds.has(c.id) && <span className="diff-stale-badge">Stale</span>}
              <button
                type="button"
                className="btn ghost sm"
                aria-label={`Delete comment on line ${c.line}`}
                onClick={() => updateComments(comments.filter((item) => item.id !== c.id))}
              >
                Delete
              </button>
            </div>
            <p className="diff-comment-body">{c.body}</p>
          </div>
        ))}
        {isDrafting && (
          <form
            className="diff-comment-form"
            onSubmit={(e) => {
              e.preventDefault();
              saveComment();
            }}
          >
            <label htmlFor="diff-comment-input" className="sr">Review comment</label>
            <textarea
              id="diff-comment-input"
              rows={2}
              autoFocus
              placeholder={`Comment on ${side} line ${line}...`}
              value={draftBody}
              onChange={(e) => setDraftBody(e.target.value)}
            />
            <div className="row-actions">
              <button type="button" className="btn sm" onClick={() => { setDraftAnchor(null); setDraftBody(''); }}>Cancel</button>
              <button type="submit" className="btn primary sm" disabled={!draftBody.trim()}>Save comment</button>
            </div>
          </form>
        )}
      </div>
    );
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
        <button type="button" className="icon-btn" aria-label="Close diff" onClick={onClose}><Icon name="close" size={16} /></button>
      </header>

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
            <button type="button" className="btn primary sm" disabled={sending} onClick={() => void sendFeedback()}>
              {sending ? 'Sending...' : sentOnce ? 'Resend feedback' : 'Send feedback'}
            </button>
          )}
        </div>
      )}

      {previewFeedback && feedbackText && (
        <pre className="diff-feedback-preview" aria-label="Feedback preview">{feedbackText}</pre>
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
                    <button
                      type="button"
                      className="diff-ln-btn"
                      aria-label={`Comment on ${row.type === 'del' ? 'old' : 'new'} line ${row.type === 'del' ? row.oldLine : row.newLine}`}
                      onClick={() => {
                        const side: DiffSide = row.type === 'del' ? 'old' : 'new';
                        const line = side === 'old' ? row.oldLine : row.newLine;
                        if (line != null) {
                          setDraftAnchor({ side, line, hunkFingerprint: row.hunkFingerprint });
                          setDraftBody('');
                        }
                      }}
                    >
                      {row.oldLine ?? ''} / {row.newLine ?? ''}
                    </button>
                    <span className="diff-code">{row.type === 'add' ? `+${row.text}` : row.type === 'del' ? `-${row.text}` : ` ${row.text}`}</span>
                  </div>
                )}
                {row.type === 'del' ? renderCommentsFor('old', row.oldLine) : renderCommentsFor('new', row.newLine)}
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
                          <button
                            type="button"
                            className="diff-ln-btn"
                            aria-label={`Comment on old line ${pair.left.line}`}
                            onClick={() => pair.left?.line != null && setDraftAnchor({ side: 'old', line: pair.left.line, hunkFingerprint: pair.left.hunkFingerprint })}
                          >
                            {pair.left.line}
                          </button>
                          <span className="diff-code">{pair.left.text}</span>
                        </>
                      )}
                    </div>
                    <div className={`diff-sbs-cell ${pair.right?.kind === 'add' ? 'ins' : ''}`}>
                      {pair.right && (
                        <>
                          <button
                            type="button"
                            className="diff-ln-btn"
                            aria-label={`Comment on new line ${pair.right.line}`}
                            onClick={() => pair.right?.line != null && setDraftAnchor({ side: 'new', line: pair.right.line, hunkFingerprint: pair.right.hunkFingerprint })}
                          >
                            {pair.right.line}
                          </button>
                          <span className="diff-code">{pair.right.text}</span>
                        </>
                      )}
                    </div>
                  </div>
                )}
                {pair.left && (pair.left.kind === 'del' || pair.left.kind === 'ctx') && renderCommentsFor('old', pair.left.line)}
                {pair.right && renderCommentsFor('new', pair.right.line)}
              </div>
            ))}
          </div>
        )}
      </div>
    </section>
  );
}
