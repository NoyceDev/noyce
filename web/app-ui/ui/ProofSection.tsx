import { useCallback, useEffect, useRef, useState } from 'react';
import type {
  ProofAttachment,
  ProofKind,
  ProofReviewState,
  ProofSummary,
  Source,
} from '../data/source';
import { useDataChanged } from '../data/changes';
import { copyText as copyPlainText } from './Copy';
import { Icon } from './Icon';
import { ImageViewer } from './ImageViewer';
import { SectionHelp } from './SectionHelp';

const KIND_LABELS: Record<ProofKind, string> = {
  screenshot: 'Screenshot',
  test: 'Test',
  log: 'Log',
  trace: 'Trace',
};

const STATE_LABELS: Record<ProofReviewState, string> = {
  unreviewed: 'Unreviewed',
  looks_good: 'Looks good',
  needs_work: 'Needs work',
};

export function formatProofSummary(summary: ProofSummary | null | undefined): string {
  if (!summary || summary.total === 0) return 'No proof';
  const count = `${summary.total} ${summary.total === 1 ? 'item' : 'items'}`;
  if (summary.needs_work > 0) return `${count}, ${summary.needs_work} needs work`;
  if (summary.looks_good === summary.total) return `${count}, all looks good`;
  if (summary.looks_good > 0) return `${count}, ${summary.looks_good} looks good`;
  return `${count}, unreviewed`;
}

function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

export function ProofSection({
  source,
  sessionId,
  compact = false,
  onSummaryChange,
  onClose,
}: {
  source: Source;
  sessionId: string;
  compact?: boolean;
  onSummaryChange?: (summary: ProofSummary) => void;
  onClose?: () => void;
}) {
  const [items, setItems] = useState<ProofAttachment[]>([]);
  const [summary, setSummary] = useState<ProofSummary>({
    total: 0,
    unreviewed: 0,
    looks_good: 0,
    needs_work: 0,
  });
  const [expanded, setExpanded] = useState(!compact);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState('');
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [thumbs, setThumbs] = useState<Record<string, string>>({});
  // Screenshots that could not load, with why; Retry clears the entry so it loads again.
  const [thumbErrors, setThumbErrors] = useState<Record<string, string>>({});
  const [textCache, setTextCache] = useState<Record<string, string>>({});
  const [copiedId, setCopiedId] = useState<string | null>(null);
  const [noteDrafts, setNoteDrafts] = useState<Record<string, string>>({});
  const [savingId, setSavingId] = useState<string | null>(null);

  // Add proof composer state
  const [adding, setAdding] = useState(false);
  const [addKind, setAddKind] = useState<ProofKind>('test');
  const [addTitle, setAddTitle] = useState('');
  const [addText, setAddText] = useState('');
  const [addNote, setAddNote] = useState('');
  const [addFile, setAddFile] = useState<{ name: string; dataBase64: string } | null>(null);
  const [submitting, setSubmitting] = useState(false);
  const fileInputRef = useRef<HTMLInputElement>(null);

  // `quiet` refreshes in place, for proof an agent added while the list is open.
  const load = useCallback(async (quiet = false) => {
    if (!source.proofList) {
      setLoading(false);
      return;
    }
    if (!quiet) setLoading(true);
    setError('');
    try {
      const res = await source.proofList(sessionId);
      setItems(res.items || []);
      setSummary(res.summary);
      onSummaryChange?.(res.summary);
    } catch (e) {
      const msg = e instanceof Error ? e.message : 'Unknown error';
      setError(`Could not load proof attachments (${msg}). Check that Noyce is running and retry.`);
    } finally {
      setLoading(false);
    }
  }, [source, sessionId, onSummaryChange]);

  useEffect(() => {
    void load();
  }, [load]);
  useDataChanged(source, ['proof'], () => void load(true));

  // Load screenshot thumbnails. A failure is kept per screenshot and shown with Retry, never as an endless spinner.
  useEffect(() => {
    if (!expanded || !source.proofContentBlobUrl) return;
    let cancelled = false;
    const screenshots = items.filter((i) => i.kind === 'screenshot' && !thumbs[i.id] && !thumbErrors[i.id]);
    for (const item of screenshots) {
      source
        .proofContentBlobUrl(sessionId, item.id)
        .then((url) => {
          if (!cancelled) {
            setThumbs((prev) => ({ ...prev, [item.id]: url }));
          }
        })
        .catch((e) => {
          if (cancelled) return;
          const msg = e instanceof Error && e.message ? e.message.replace(/[.\s]+$/, '') : 'Noyce did not answer';
          setThumbErrors((prev) => ({ ...prev, [item.id]: msg }));
        });
    }
    return () => {
      cancelled = true;
    };
  }, [expanded, items, sessionId, source, thumbs, thumbErrors]);
  const retryThumb = (id: string) => setThumbErrors((prev) => { const next = { ...prev }; delete next[id]; return next; });

  const selected = items.find((i) => i.id === selectedId) || null;

  // Load text content when a non-screenshot item is selected
  useEffect(() => {
    if (!selected || selected.kind === 'screenshot' || !source.proofContentText) return;
    if (textCache[selected.id] !== undefined) return;
    let cancelled = false;
    source
      .proofContentText(sessionId, selected.id)
      .then((txt) => {
        if (!cancelled) setTextCache((prev) => ({ ...prev, [selected.id]: txt }));
      })
      .catch((e) => {
        if (!cancelled) {
          const msg = e instanceof Error ? e.message : 'Unknown error';
          setError(`Could not read proof output (${msg}). Refresh the proof list and retry.`);
        }
      });
    return () => {
      cancelled = true;
    };
  }, [selected, sessionId, source, textCache]);

  const updateReview = async (item: ProofAttachment, nextState: ProofReviewState, note?: string) => {
    if (!source.proofReview) return;
    setSavingId(item.id);
    setError('');
    try {
      const res = await source.proofReview(sessionId, item.id, nextState, note);
      setItems((prev) => prev.map((x) => (x.id === item.id ? res.item : x)));
      setSummary(res.summary);
      onSummaryChange?.(res.summary);
    } catch (e) {
      const msg = e instanceof Error ? e.message : 'Unknown error';
      setError(`Could not save review state (${msg}). Retry in a moment.`);
    } finally {
      setSavingId(null);
    }
  };

  const removeItem = async (item: ProofAttachment) => {
    if (!source.proofDelete) return;
    setSavingId(item.id);
    setError('');
    try {
      const res = await source.proofDelete(sessionId, item.id);
      setItems((prev) => prev.filter((x) => x.id !== item.id));
      if (selectedId === item.id) setSelectedId(null);
      setSummary(res.summary);
      onSummaryChange?.(res.summary);
    } catch (e) {
      const msg = e instanceof Error ? e.message : 'Unknown error';
      setError(`Could not remove proof item (${msg}). Refresh the proof list and retry.`);
    } finally {
      setSavingId(null);
    }
  };

  const handleFilePick = (file: File | undefined) => {
    if (!file) return;
    const reader = new FileReader();
    reader.onload = () => {
      const result = typeof reader.result === 'string' ? reader.result : '';
      setAddFile({ name: file.name, dataBase64: result });
      if (!addTitle.trim()) setAddTitle(file.name);
      if (file.type.startsWith('image/')) setAddKind('screenshot');
    };
    reader.onerror = () => {
      setError('Could not read the selected file because the browser blocked access. Re-select the file and retry.');
    };
    reader.readAsDataURL(file);
  };

  const handleAddSubmit = async () => {
    if (!source.proofAdd) return;
    setError('');
    if (addKind === 'screenshot' && !addFile) {
      setError('Could not attach screenshot because no image file was selected. Choose an image file and retry.');
      return;
    }
    if (addKind !== 'screenshot' && !addFile && !addText.trim()) {
      setError('Could not attach proof because no output text or file was provided. Paste output or choose a file and retry.');
      return;
    }
    setSubmitting(true);
    try {
      const res = await source.proofAdd(sessionId, {
        kind: addKind,
        title: addTitle.trim() || undefined,
        note: addNote.trim() || undefined,
        source: 'user',
        ...(addFile
          ? { data_base64: addFile.dataBase64, filename: addFile.name }
          : { text: addText, filename: `${addKind}-output.txt` }),
      });
      setItems((prev) => [res.item, ...prev]);
      setSummary(res.summary);
      onSummaryChange?.(res.summary);
      setSelectedId(res.item.id);
      setAdding(false);
      setAddTitle('');
      setAddText('');
      setAddNote('');
      setAddFile(null);
    } catch (e) {
      const msg = e instanceof Error ? e.message : 'Unknown error';
      setError(msg);
    } finally {
      setSubmitting(false);
    }
  };

  const copyText = async (id: string, text: string) => {
    if (await copyPlainText(text)) {
      setCopiedId(id);
      window.setTimeout(() => setCopiedId((cur) => (cur === id ? null : cur)), 1800);
    } else {
      setError('Could not copy to clipboard because clipboard access was denied. Select the text and copy it manually.');
    }
  };

  if (!source.proofList) return null;

  return (
    <section className={`proof-section${compact ? ' is-compact' : ''}`} aria-label="Proof attachments">
      <div className="proof-head">
        {compact ? (
          <button type="button" className="ov-row proof-disclosure" aria-expanded={expanded} onClick={() => setExpanded((open) => !open)}>
            <Icon name="attach" /><span className="grow">Proof</span>
            <span className="meta">{formatProofSummary(summary)}</span>
            <Icon name={expanded ? 'chevronDown' : 'chevronRight'} size={14} />
          </button>
        ) : (
          <div className="proof-head-title">
            <span className="proof-heading">Proof</span>
            <span className={`proof-summary-badge${summary.needs_work > 0 ? ' is-warn' : summary.total > 0 && summary.looks_good === summary.total ? ' is-good' : ''}`}>
              {formatProofSummary(summary)}
            </span>
          </div>
        )}
        <div className="proof-head-actions">
          <button
            type="button"
            className="btn ghost proof-add-toggle"
            onClick={() => { setExpanded(true); setAdding(!expanded || !adding); }}
          >
            {expanded && adding ? 'Cancel' : 'Add proof'}
          </button>
          {onClose && (
            <button type="button" className="btn ghost" aria-label="Close proof" onClick={onClose}>
              <Icon name="close" />
            </button>
          )}
        </div>
      </div>

      {expanded && error && (
        <div className="proof-error" role="alert">
          {error}
        </div>
      )}

      {expanded && adding && (
        <div className="proof-composer" role="form" aria-label="Add proof attachment">
          <div className="proof-kind-row" role="group" aria-label="Proof kind">
            {(['screenshot', 'test', 'log', 'trace'] as ProofKind[]).map((k) => (
              <button
                key={k}
                type="button"
                className={`proof-pill${addKind === k ? ' is-active' : ''}`}
                aria-pressed={addKind === k}
                onClick={() => setAddKind(k)}
              >
                {KIND_LABELS[k]}
              </button>
            ))}
          </div>
          <input
            type="text"
            className="proof-input"
            placeholder="Title (optional, e.g. Mobile 390px layout)"
            value={addTitle}
            onChange={(e) => setAddTitle(e.target.value)}
          />
          <div className="proof-file-row">
            <input
              ref={fileInputRef}
              type="file"
              className="proof-file-hidden"
              accept={addKind === 'screenshot' ? 'image/*' : '*/*'}
              onChange={(e) => handleFilePick(e.target.files?.[0])}
            />
            <button
              type="button"
              className="btn ghost"
              onClick={() => fileInputRef.current?.click()}
            >
              {addFile ? `File: ${addFile.name}` : 'Choose file'}
            </button>
            {addFile && (
              <button type="button" className="btn ghost" onClick={() => setAddFile(null)}>
                Clear
              </button>
            )}
          </div>
          {addKind !== 'screenshot' && !addFile && (
            <textarea
              className="proof-textarea"
              rows={4}
              placeholder="Paste test output, log lines, or trace..."
              value={addText}
              onChange={(e) => setAddText(e.target.value)}
            />
          )}
          <input
            type="text"
            className="proof-input"
            placeholder="Note (optional)"
            value={addNote}
            onChange={(e) => setAddNote(e.target.value)}
          />
          <div className="proof-composer-actions">
            <button
              type="button"
              className="btn primary"
              disabled={submitting}
              onClick={() => void handleAddSubmit()}
            >
              {submitting ? 'Attaching...' : 'Attach proof'}
            </button>
          </div>
        </div>
      )}

      {expanded && (loading ? (
        <div className="proof-empty">Loading proof...</div>
      ) : items.length === 0 ? (
        <div className="proof-empty">
          <SectionHelp doc="proof" topic="Proof">
            No proof attached yet. Proof is evidence that the work is done, like screenshots, test output or logs, kept with this chat for review. Agents add it with <code>noyce proof add</code>, or use Add proof.
          </SectionHelp>
        </div>
      ) : (
        <div className="proof-list" role="list">
          {items.map((item) => {
            const isSelected = selectedId === item.id;
            const draftNote = noteDrafts[item.id] ?? item.review_note ?? '';
            return (
              <div
                key={item.id}
                role="listitem"
                className={`proof-card${isSelected ? ' is-selected' : ''}`}
              >
                <button
                  type="button"
                  className="proof-card-main"
                  onClick={() => setSelectedId(isSelected ? null : item.id)}
                >
                  {item.kind === 'screenshot' ? (
                    <div className="proof-thumb">
                      {thumbs[item.id] ? (
                        <img src={thumbs[item.id]} alt={item.title} />
                      ) : (
                        <span className="proof-thumb-placeholder" title={thumbErrors[item.id] ? 'Could not load this screenshot' : undefined}>{thumbErrors[item.id] ? '!' : 'IMG'}</span>
                      )}
                    </div>
                  ) : (
                    <div className="proof-kind-badge">{KIND_LABELS[item.kind]}</div>
                  )}
                  <div className="proof-card-meta">
                    <span className="proof-card-title">{item.title}</span>
                    <span className="proof-card-sub">
                      {KIND_LABELS[item.kind]} · {formatBytes(item.byte_size)} · {item.source}
                    </span>
                    {item.review_note && (
                      <span className="proof-card-note">{item.review_note}</span>
                    )}
                  </div>
                  <span className={`proof-state-badge is-${item.review_state}`}>
                    {STATE_LABELS[item.review_state]}
                  </span>
                </button>

                <div className="proof-review-bar" role="group" aria-label={`Review state for ${item.title}`}>
                  {(['unreviewed', 'looks_good', 'needs_work'] as ProofReviewState[]).map((st) => (
                    <button
                      key={st}
                      type="button"
                      className={`proof-state-btn is-${st}${item.review_state === st ? ' is-active' : ''}`}
                      disabled={savingId === item.id}
                      aria-pressed={item.review_state === st}
                      onClick={() => void updateReview(item, st, draftNote)}
                    >
                      {STATE_LABELS[st]}
                    </button>
                  ))}
                  <button
                    type="button"
                    className="btn ghost proof-delete-btn"
                    aria-label={`Remove ${item.title}`}
                    disabled={savingId === item.id}
                    onClick={() => void removeItem(item)}
                  >
                    Remove
                  </button>
                </div>

                {(item.review_state === 'needs_work' || isSelected) && (
                  <div className="proof-note-row">
                    <input
                      type="text"
                      className="proof-input"
                      aria-label={`Review note for ${item.title}`}
                      placeholder="Add a review note (e.g. what needs work)..."
                      value={draftNote}
                      onChange={(e) =>
                        setNoteDrafts((prev) => ({ ...prev, [item.id]: e.target.value }))
                      }
                    />
                    <button
                      type="button"
                      className="btn ghost"
                      disabled={savingId === item.id}
                      onClick={() => void updateReview(item, item.review_state, draftNote)}
                    >
                      Save note
                    </button>
                  </div>
                )}

                {isSelected && (
                  <div className="proof-viewer">
                    {item.kind === 'screenshot' ? (
                      thumbs[item.id] ? (
                        <div className="proof-image-stage">
                          <ImageViewer src={thumbs[item.id]} alt={item.title} />
                        </div>
                      ) : thumbErrors[item.id] ? (
                        <div className="proof-empty proof-image-error" role="alert">
                          <span>Could not load this screenshot: {thumbErrors[item.id]}. Check that Noyce is running, then retry.</span>
                          <button type="button" className="btn sm" onClick={() => retryThumb(item.id)}>Retry</button>
                        </div>
                      ) : !source.proofContentBlobUrl ? (
                        <div className="proof-empty">This screenshot cannot be shown on this device. Open the chat in Noyce on the computer to see it.</div>
                      ) : (
                        <div className="proof-empty" role="status">Loading image...</div>
                      )
                    ) : (
                      <div className="proof-text-viewer">
                        <div className="proof-text-bar">
                          <span className="proof-text-label">{item.title}</span>
                          <button
                            type="button"
                            className="btn ghost"
                            onClick={() => void copyText(item.id, textCache[item.id] || '')}
                          >
                            {copiedId === item.id ? 'Copied' : 'Copy'}
                          </button>
                        </div>
                        <pre className="proof-pre">{textCache[item.id] ?? 'Loading output...'}</pre>
                      </div>
                    )}
                  </div>
                )}
              </div>
            );
          })}
        </div>
      ))}
    </section>
  );
}
