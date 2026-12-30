import { Fragment, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type CSSProperties } from 'react';
import { createPortal } from 'react-dom';
import { clickedDialogBackdrop } from './dismiss';
import type { Change, Model, Source } from '../data/source';
import {
  anchorComments,
  anchorContext,
  formatReviewFeedback,
  markSent,
  parseUnifiedPatch,
  patchRevision,
  reviewBatch,
  reviewSummary,
  setResolved,
  type CommentAnchor,
  type DiffComment,
  type DiffSide,
  type ParsedDiffRow,
  type ReviewTarget,
} from './diff-review';
import {
  buildDiffItems,
  changeAtOffset,
  changeStarts,
  countChanges,
  extractFilePatch,
  ignoreWhitespace,
  stepChange,
  toSplitItems,
  type DiffItem,
  type FoldItem,
} from './diff-nav';
import { agentName } from './format';
import { OpenExternalFile } from './OpenExternalFile';
import { Icon } from './Icon';
import { FileSelection } from './SendToAgent';
import { usePref } from './prefs';
import { ariaKeys, inBrackets, keysOf, shortcutFor, useOverrides } from './shortcuts';
import { Select, SelectOption } from './Select';
import { useTransientNotice } from './live';
import { Toast } from './Toast';

interface DraftAnchor {
  side: DiffSide;
  line: number;
  hunkFingerprint: string;
  endLine?: number;
}

/** A way to start a new chat that gets the review as its first message (offered when no open chat can take it). */
export interface NewChatOffer {
  /** Agents Noyce can start here, the suggested one first. */
  agents: { id: string; name: string }[];
  /** Catalog models offered per agent for the initial chat launch. */
  models?: Model[];
  /** The folder the new chat starts in, as the person knows it. */
  folder: string;
  /** Starts the chat in the folder with `feedback` as its first message; returns the new chat's id. */
  start: (agent: string, feedback: string, id: string, model?: string) => Promise<string>;
  /** Opens the new chat once its comments are marked as sent. */
  open: (chatId: string) => void;
}

/** Whole-file diff for the open file, keyed by the file and the revision of its usual diff. */
type FullFile =
  | { key: string; state: 'loading' }
  | { key: string; state: 'ready'; patch: string }
  | { key: string; state: 'error' | 'too-large' | 'old-desktop'; message: string };

/** More context than any file within the diff size limit has lines: git then returns the whole file as one hunk. */
const WHOLE_FILE_CONTEXT = 1_000_000;

const lineKey = (side: DiffSide, line: number) => side + ':' + line;
const plural = (n: number, one: string, many = one + 's') => `${n} ${n === 1 ? one : many}`;

/** Fields where letters are typed, and widgets that use letter keys themselves. */
const OWN_KEYS = 'input, textarea, select, dialog, [contenteditable="true"], [role="combobox"], [role="listbox"], [role="menu"]';

interface ViewOption {
  kind: 'radio' | 'check';
  label: string;
  checked: boolean;
  onSelect: () => void;
  /** Draws a separator above this item. */
  group?: boolean;
}

/**
 * The View menu: layout and display options as checkable items, so they take one button in the header.
 * The menu is drawn on the page itself, placed by the button: a pane's own box would clip it.
 */
function ViewMenu({ options }: { options: ViewOption[] }) {
  const [open, setOpen] = useState(false);
  const [place, setPlace] = useState<CSSProperties>({ visibility: 'hidden' });
  const menu = useRef<HTMLDivElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  useLayoutEffect(() => {
    if (!open) return;
    const fit = () => {
      const anchor = trigger.current?.getBoundingClientRect();
      if (!anchor) return;
      const margin = 8;
      const height = (menu.current?.scrollHeight ?? 0) + 2;
      const below = window.innerHeight - anchor.bottom - margin - 4;
      const above = anchor.top - margin - 4;
      const right = Math.max(margin, window.innerWidth - anchor.right);
      setPlace(height <= below || below >= above
        ? { position: 'fixed', zIndex: 70, right, top: anchor.bottom + 4, maxHeight: below, overflowY: 'auto' }
        : { position: 'fixed', zIndex: 70, right, bottom: window.innerHeight - anchor.top + 4, maxHeight: above, overflowY: 'auto' });
    };
    fit();
    window.addEventListener('resize', fit);
    return () => window.removeEventListener('resize', fit);
  }, [open]);
  useEffect(() => {
    if (!open) return;
    menu.current?.querySelector<HTMLElement>('[role^="menuitem"]')?.focus({ preventScroll: true });
    const away = (event: PointerEvent) => {
      const target = event.target as Node;
      if (!menu.current?.contains(target) && !trigger.current?.contains(target)) setOpen(false);
    };
    document.addEventListener('pointerdown', away, true);
    return () => document.removeEventListener('pointerdown', away, true);
  }, [open]);
  const close = () => { setOpen(false); trigger.current?.focus(); };
  const onKeyDown = (event: React.KeyboardEvent) => {
    const items = Array.from(menu.current?.querySelectorAll<HTMLElement>('[role^="menuitem"]') ?? []);
    const at = items.indexOf(document.activeElement as HTMLElement);
    const move = (to: number) => { event.preventDefault(); items[(to + items.length) % items.length]?.focus({ preventScroll: true }); };
    if (event.key === 'Escape') { event.preventDefault(); event.stopPropagation(); close(); }
    else if (event.key === 'ArrowDown') move(at + 1);
    else if (event.key === 'ArrowUp') move(at - 1);
    else if (event.key === 'Home') move(0);
    else if (event.key === 'End') move(items.length - 1);
    else if (event.key === 'Tab') setOpen(false);
  };
  return (
    <div className="diff-view-menu">
      <button ref={trigger} type="button" className="btn sm" aria-haspopup="menu" aria-expanded={open} title="Layout and display options"
        onClick={() => { setPlace({ visibility: 'hidden' }); setOpen(!open); }}>
        View<Icon name="chevronDown" size={14} />
      </button>
      {open && createPortal(
        <div ref={menu} className="menu diff-menu" role="menu" aria-label="View options" style={place} onKeyDown={onKeyDown}>
          {options.map((option) => (
            <Fragment key={option.label}>
              {option.group && <div className="menu-sep" role="separator" />}
              <button type="button" className="menu-item" role={option.kind === 'radio' ? 'menuitemradio' : 'menuitemcheckbox'}
                aria-checked={option.checked} onClick={option.onSelect}>
                <span className="diff-menu-check" aria-hidden="true">{option.checked && <Icon name="check" size={14} />}</span>
                <span className="grow">{option.label}</span>
              </button>
            </Fragment>
          ))}
        </div>, document.body,
      )}
    </div>
  );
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
  targets,
  chatTitle,
  reviewNote,
  newChat,
  readOnlyReason,
  layoutControl,
  unchangedNote,
}: {
  change: Change;
  changes?: Change[];
  onSelectChange?: (c: Change) => void;
  source: Source;
  sessionId: string;
  width: number;
  onClose: () => void;
  /** Sends the review batch to `targetId`, one of `targets`. */
  onSendFeedback?: (feedback: string, id: string, targetId: string) => Promise<boolean>;
  /** Chats that can receive the review, this chat first when it can. Leave out for this chat only. */
  targets?: ReviewTarget[];
  /** The title of the chat whose changes these are, named in reviews sent to another chat. */
  chatTitle?: string;
  /** One line saying where comments go, when it is not this chat (a chat Noyce only watches). */
  reviewNote?: string;
  /** Offered when `targets` is empty: start a new chat with the review as its first message. */
  newChat?: NewChatOffer;
  /** Set where line comments cannot work at all (a pull request diff from the forge); says why, and comments are off. */
  readOnlyReason?: string;
  layoutControl?: React.ReactNode;
  /** Set when the unchanged lines cannot be read (a pull request diff, not this folder); says why. */
  unchangedNote?: string;
}) {
  const [mode, setMode] = usePref<'inline' | 'split'>('diff-layout', 'inline');
  const [collapse, setCollapse] = usePref('diff-hide-unchanged', true);
  const [ignoreWs, setIgnoreWs] = usePref('diff-ignore-whitespace', false);
  const [wrap, setWrap] = usePref('diff-wrap-lines', false);
  const overrides = useOverrides();
  const keys = (id: 'next-change' | 'previous-change' | 'next-file' | 'previous-file') => {
    const chord = keysOf(id, overrides);
    return { aria: chord ? ariaKeys(chord).toLowerCase() : undefined, title: inBrackets(chord).toLowerCase() };
  };
  const [comments, setComments] = useState<DiffComment[]>([]);
  const [draftAnchor, setDraftAnchor] = useState<DraftAnchor | null>(null);
  const [editing, setEditing] = useState<DiffComment | null>(null);
  const [draftBody, setDraftBody] = useState('');
  const [sendOpen, setSendOpen] = useState(false);
  const [showResolved, setShowResolved] = useState(false);
  const [stripOpen, setStripOpen] = useState(false);
  const [sending, setSending] = useState(false);
  /** Comments the agent already got whose sent state could not be saved yet; Send then retries only the save. */
  const [unsavedSent, setUnsavedSent] = useState<DiffComment[] | null>(null);
  const toast = useTransientNotice();
  const [, setNotice] = toast;
  const [saving, setSaving] = useState(false);
  const [ready, setReady] = useState(false);
  const [error, setError] = useState('');
  const [target, setTarget] = useState(sessionId);
  const [newAgent, setNewAgent] = useState('');
  const [newModel, setNewModel] = useState('');
  const [full, setFull] = useState<FullFile | null>(null);
  const [expanded, setExpanded] = useState<ReadonlySet<string>>(() => new Set());
  const [current, setCurrent] = useState(-1);
  const pane = useRef<HTMLElement>(null);
  const editor = useRef<HTMLDialogElement>(null);
  const sendSheet = useRef<HTMLDialogElement>(null);
  const body = useRef<HTMLDivElement>(null);
  const drag = useRef<DraftAnchor | null>(null);
  const rangeOpened = useRef(false);
  const ignoreScrollUntil = useRef(0);
  const pendingJump = useRef<{ file: string; side: DiffSide; line: number } | null>(null);
  /** True while the diff is the pane the person used last, so its keys work with focus on nothing. */
  const lastUsed = useRef(false);
  const keyHandler = useRef<(e: KeyboardEvent | React.KeyboardEvent) => void>(() => undefined);

  // Review comments sit on the folder's changes, not on what one turn changed.
  const turn = change.turn?.id;
  useEffect(() => {
    if (turn) return undefined;
    let alive = true;
    void source.command({ type: 'review_drafts', session_id: sessionId }, 'review_drafts').then((reply) => {
      if (!alive) return;
      setComments(reply.comments as DiffComment[]);
      setReady(true);
    }).catch((cause: Error) => {
      if (alive) setError('Could not load review comments. ' + cause.message + ' Reopen the diff to retry.');
    });
    return () => { alive = false; };
  }, [source, sessionId, turn]);

  useEffect(() => { if (draftAnchor) editor.current?.showModal(); }, [draftAnchor]);
  useEffect(() => { if (sendOpen) sendSheet.current?.showModal(); }, [sendOpen]);

  /** Saves the whole comment list; returns why it failed, or null. */
  const saveComments = async (next: DiffComment[]): Promise<string | null> => {
    setSaving(true);
    setError('');
    try {
      await source.command({ type: 'review_drafts', session_id: sessionId, expected: comments, comments: next }, 'review_drafts');
      setComments(next);
      return null;
    } catch (cause) {
      return cause instanceof Error ? cause.message : 'The store did not respond.';
    } finally {
      setSaving(false);
    }
  };

  const updateComments = async (next: DiffComment[]) => {
    const failed = await saveComments(next);
    if (failed) setError('Could not save review comments. ' + failed + ' Reopen the diff to reload saved comments.');
    return !failed;
  };

  // The changes list is read again while the agent works; follow it so edits show and comments re-anchor.
  const live = useMemo(
    () => changes?.find((c) => c.file === change.file && !c.pending && c.patch) ?? change,
    [changes, change],
  );
  const shortRows = useMemo(() => parseUnifiedPatch(live.patch || ''), [live.patch]);
  const revision = useMemo(() => patchRevision(live.patch || ''), [live.patch]);
  const fullKey = live.file + '\n' + revision;
  const fullRows = useMemo(
    () => (full?.key === fullKey && full.state === 'ready' ? parseUnifiedPatch(full.patch) : null),
    [full, fullKey],
  );
  const viewRows = useMemo(() => {
    const rows = fullRows ?? shortRows;
    return ignoreWs ? ignoreWhitespace(rows) : rows;
  }, [fullRows, shortRows, ignoreWs]);
  const items: DiffItem[] = useMemo(() => {
    const inline = buildDiffItems(viewRows, { collapse, full: fullRows !== null, expanded });
    return mode === 'split' ? toSplitItems(inline) : inline;
  }, [viewRows, collapse, fullRows, expanded, mode]);
  const starts = useMemo(() => changeStarts(items), [items]);
  /** For each item, the number of the change it belongs to, or -1 for unchanged lines and folds. */
  const changeOf = useMemo(() => {
    const out = new Int32Array(items.length).fill(-1);
    starts.forEach((start, k) => {
      for (let i = start; i < items.length; i++) {
        const item = items[i];
        const changed = item.kind === 'line' ? item.row.type !== 'ctx'
          : item.kind === 'pair' ? item.left?.type === 'del' || item.right?.type === 'add' : false;
        if (!changed) break;
        out[i] = k;
      }
    });
    return out;
  }, [items, starts]);
  const whitespaceOnly = ignoreWs && countChanges(viewRows) === 0 && countChanges(fullRows ?? shortRows) > 0;

  /** Lines a comment can sit on, with their hunk: the lines of the usual diff, not lines opened from a fold. */
  const commentable = useMemo(() => {
    const map = new Map<string, string>();
    for (const row of shortRows) {
      if (row.type === 'hunk') continue;
      if (row.type === 'del' && row.oldLine != null) map.set(lineKey('old', row.oldLine), row.hunkFingerprint);
      if (row.type !== 'del' && row.newLine != null) map.set(lineKey('new', row.newLine), row.hunkFingerprint);
    }
    return map;
  }, [shortRows]);

  const anchors = useMemo(() => {
    const byFile = new Map<string, ParsedDiffRow[]>();
    for (const c of changes ?? []) if (!c.pending && c.patch && c.file !== live.file) byFile.set(c.file, parseUnifiedPatch(c.patch));
    if (shortRows.length > 0) byFile.set(live.file, shortRows);
    return anchorComments(comments, byFile);
  }, [comments, changes, live.file, shortRows]);
  const summary = useMemo(() => reviewSummary(comments, anchors), [comments, anchors]);
  const batch = useMemo(() => reviewBatch(comments), [comments]);

  /** The item each shown line sits in, so a comment can be drawn under its line. */
  const itemOfLine = useMemo(() => {
    const map = new Map<string, number>();
    items.forEach((item, index) => {
      if (item.kind === 'line') {
        const row = item.row;
        const side: DiffSide = row.type === 'del' ? 'old' : 'new';
        const line = row.type === 'del' ? row.oldLine : row.newLine;
        if (line != null) map.set(lineKey(side, line), index);
      } else if (item.kind === 'pair') {
        if (item.left?.type === 'del' && item.left.oldLine != null) map.set(lineKey('old', item.left.oldLine), index);
        if (item.right?.newLine != null) map.set(lineKey('new', item.right.newLine), index);
      }
    });
    return map;
  }, [items]);

  /** Comments drawn under their lines, by item; the rest go in the strip at the top of the diff. */
  const { inlineAt, elsewhere, commentedLines } = useMemo(() => {
    const at = new Map<number, DiffComment[]>();
    const rest: DiffComment[] = [];
    const marked = new Set<string>();
    const sorted = [...comments].sort((a, b) => a.file.localeCompare(b.file) || (anchors.get(a.id)?.line ?? a.line) - (anchors.get(b.id)?.line ?? b.line));
    for (const comment of sorted) {
      if (comment.resolved && !showResolved) continue;
      const anchor = anchors.get(comment.id);
      const placed = comment.file === live.file && anchor && (anchor.status === 'current' || anchor.status === 'moved');
      const index = placed ? itemOfLine.get(lineKey(comment.side, anchor.endLine ?? anchor.line)) : undefined;
      if (index === undefined || !anchor) { rest.push(comment); continue; }
      at.set(index, [...(at.get(index) ?? []), comment]);
      if (!comment.resolved) for (let n = anchor.line; n <= (anchor.endLine ?? anchor.line); n++) marked.add(lineKey(comment.side, n));
    }
    return { inlineAt: at, elsewhere: rest, commentedLines: marked };
  }, [comments, anchors, live.file, itemOfLine, showResolved]);

  const targetList = useMemo<ReviewTarget[]>(
    () => targets ?? [{ id: sessionId, title: chatTitle || 'This chat', agent: '', owner: true }],
    [targets, sessionId, chatTitle],
  );
  const startNew = targetList.length === 0 && !!newChat && newChat.agents.length > 0;
  const canSend = startNew || (!!onSendFeedback && targetList.length > 0);
  const targetId = targetList.some((t) => t.id === target) ? target : targetList[0]?.id ?? '';
  const targetChat = targetList.find((t) => t.id === targetId);
  const ownerTitle = chatTitle ?? targetList.find((t) => t.owner)?.title ?? 'this chat';
  const feedbackText = formatReviewFeedback(batch, anchors, targetChat?.owner ? {} : { fromChat: ownerTitle });
  const agentId = newChat?.agents.some((a) => a.id === newAgent) ? newAgent : newChat?.agents[0]?.id ?? '';
  const newAgentModels = (newChat?.models ?? []).filter((m) => m.agent === agentId && m.id !== '@default');
  const pickedNewModel = newAgentModels.some((m) => m.id === newModel) ? newModel : '';
  const destination = startNew ? 'a new chat' : !targetChat || targetChat.owner ? 'the agent' : targetChat.title;

  const list = changes && changes.length > 0 ? changes : [change];
  const currentIndex = list.findIndex((c) => c.file === change.file);
  const hasPrev = currentIndex > 0;
  const hasNext = currentIndex >= 0 && currentIndex < list.length - 1;
  const busy = saving || sending || unsavedSent !== null;

  // A different file starts at its top with nothing current and every fold closed.
  useEffect(() => {
    setCurrent(-1);
    setExpanded(new Set());
    if (body.current) body.current.scrollTop = 0;
  }, [change.file]);

  // Opening a diff, from anywhere, puts focus in its lines so n, p, j and k work at once.
  useEffect(() => {
    body.current?.focus({ preventScroll: true });
    lastUsed.current = true;
  }, [change]);

  const loadFull = useCallback(() => {
    if (full?.key === fullKey && full.state !== 'error') return;
    if (unchangedNote) { setFull({ key: fullKey, state: 'too-large', message: unchangedNote }); return; }
    setFull({ key: fullKey, state: 'loading' });
    const type = turn ? 'turn_diff' : 'session_changes';
    const request: Record<string, unknown> = { type, session_id: live.turn?.chat ?? sessionId, turn, path: live.file, context: WHOLE_FILE_CONTEXT };
    if (live.git?.oldPath) request.old_path = live.git.oldPath;
    source.command(request, type, 30000).then((reply) => {
      const patch = extractFilePatch(typeof reply.diff === 'string' ? reply.diff : '', live.file);
      const hunks = patch.match(/^@@ /gm)?.length ?? 0;
      const first = /^@@ -(\d+)(?:,\d+)? \+(\d+)/.exec(patch);
      if (!patch) {
        setFull(reply.truncated === true
          ? { key: fullKey, state: 'too-large', message: 'This file is too large to show in full, so only the changed lines are shown.' }
          : { key: fullKey, state: 'error', message: 'This file has no changes now. Open it again from Changes to see its latest diff.' });
      } else if (hunks !== 1 || !first || Number(first[1]) > 1 || Number(first[2]) > 1) {
        // An older desktop (here or on an SSH host's chat) ignores the request for the whole file and sends the usual diff.
        setFull({ key: fullKey, state: 'old-desktop', message: 'The computer running this chat sent only the changed lines, so unchanged lines cannot be shown. Updating Noyce there fixes this for chats on that computer.' });
      } else {
        setFull({ key: fullKey, state: 'ready', patch });
      }
    }).catch((cause: Error) => {
      setFull({ key: fullKey, state: 'error', message: 'Could not load the rest of the file. ' + (cause.message || 'Noyce did not answer.') + ' Select a fold to try again.' });
    });
  }, [full, fullKey, live.file, live.git?.oldPath, live.turn?.chat, sessionId, source, turn, unchangedNote]);

  const fullHere = full?.key === fullKey ? full : null;
  const needsFull = shortRows.length > 0 && !fullRows
    && items.some((item) => item.kind === 'fold' && !item.loaded && (!collapse || expanded.has(item.key)));
  useEffect(() => {
    if (needsFull && !fullHere) loadFull();
  }, [needsFull, fullHere, loadFull]);

  const openFold = (fold: FoldItem) => {
    setExpanded((keys) => new Set(keys).add(fold.key));
    // After a failed load, opening a fold is the retry.
    if (!fold.loaded && fullHere?.state === 'error') setFull(null);
  };

  /** Scrolls the diff so `el` sits near the top, without moving any outer container. */
  const scrollToElement = (el: HTMLElement) => {
    const scroller = body.current;
    if (!scroller) return;
    ignoreScrollUntil.current = performance.now() + 200;
    scroller.scrollTop += el.getBoundingClientRect().top - scroller.getBoundingClientRect().top - 32;
  };

  const goToChange = (k: number) => {
    const el = body.current?.querySelector<HTMLElement>(`[data-change="${k}"]`);
    if (!el) return;
    setCurrent(k);
    scrollToElement(el);
    const button = el.querySelector<HTMLButtonElement>('.diff-ln-btn:not(:disabled)');
    (button ?? body.current)?.focus({ preventScroll: true });
  };

  const stepTo = (direction: 1 | -1) => {
    const next = stepChange(starts.length, current, direction);
    if (next !== null) goToChange(next);
  };

  const stepFile = (direction: 1 | -1) => {
    const next = list[currentIndex + direction];
    if (!onSelectChange || currentIndex < 0 || !next) return;
    onSelectChange(next);
  };

  // Scrolling by hand moves "Change 3 of 12" to the change at the upper third of the view.
  useEffect(() => {
    const scroller = body.current;
    if (!scroller) return;
    let frame = 0;
    const onScroll = () => {
      if (frame || performance.now() < ignoreScrollUntil.current) return;
      frame = requestAnimationFrame(() => {
        frame = 0;
        const marks = scroller.querySelectorAll<HTMLElement>('[data-change]');
        const line = scroller.getBoundingClientRect().top + scroller.clientHeight / 3;
        setCurrent(changeAtOffset(marks.length, (i) => marks[i].getBoundingClientRect().top, line));
      });
    };
    scroller.addEventListener('scroll', onScroll, { passive: true });
    return () => {
      scroller.removeEventListener('scroll', onScroll);
      if (frame) cancelAnimationFrame(frame);
    };
  }, []);

  // Show on a comment in another file waits for that file to open, then jumps to its line.
  useEffect(() => {
    const jump = pendingJump.current;
    if (!jump || jump.file !== live.file) return;
    pendingJump.current = null;
    const el = body.current?.querySelector<HTMLElement>(`[data-line="${lineKey(jump.side, jump.line)}"]`);
    if (el) scrollToElement(el);
  }, [items, live.file]);

  keyHandler.current = (e) => {
    if (e.defaultPrevented) return;
    const from = e.target as HTMLElement | null;
    if (from?.closest?.(OWN_KEYS)) return;
    const action = shortcutFor(e, ['next-change', 'previous-change', 'next-file', 'previous-file']);
    if (action) {
      e.preventDefault();
      if (action === 'next-change') stepTo(1);
      else if (action === 'previous-change') stepTo(-1);
      else stepFile(action === 'next-file' ? 1 : -1);
    } else if (e.key === 'F7' && !e.ctrlKey && !e.metaKey && !e.altKey) {
      e.preventDefault();
      stepTo(e.shiftKey ? -1 : 1);
    }
  };

  // The keys also work when the diff was the last pane used and focus has fallen back to the page
  // (after clicking its header text, say); focus anywhere else keeps those keys for itself.
  useEffect(() => {
    const mark = (event: Event) => { lastUsed.current = !!pane.current?.contains(event.target as Node); };
    const onKey = (event: KeyboardEvent) => {
      const active = document.activeElement;
      if (!lastUsed.current || (active && active !== document.body && active !== document.documentElement)) return;
      keyHandler.current(event);
    };
    document.addEventListener('pointerdown', mark, true);
    document.addEventListener('focusin', mark, true);
    document.addEventListener('keydown', onKey);
    return () => {
      document.removeEventListener('pointerdown', mark, true);
      document.removeEventListener('focusin', mark, true);
      document.removeEventListener('keydown', onKey);
    };
  }, []);

  const showComment = (comment: DiffComment, anchor: CommentAnchor | undefined) => {
    const line = anchor && anchor.status !== 'outdated' ? anchor.line : comment.line;
    if (comment.file !== live.file) {
      const other = list.find((c) => c.file === comment.file);
      if (!other || !onSelectChange) return;
      pendingJump.current = { file: comment.file, side: comment.side, line };
      onSelectChange(other);
      return;
    }
    const el = body.current?.querySelector<HTMLElement>(`[data-line="${lineKey(comment.side, line)}"]`);
    if (el) scrollToElement(el);
  };

  const openDraft = (anchor: DraftAnchor, comment: DiffComment | null = null) => {
    if (readOnlyReason || !ready || busy) return;
    setEditing(comment);
    setDraftBody(comment?.body ?? '');
    setDraftAnchor(anchor);
  };

  const cancelDraft = () => setDraftAnchor(null);

  const saveComment = async () => {
    if (!draftAnchor || !draftBody.trim() || saving) return;
    const { side, line, endLine, hunkFingerprint } = draftAnchor;
    const next: DiffComment = editing
      ? { ...editing, body: draftBody.trim() }
      : {
        id: crypto.randomUUID(), file: live.file, side, line, endLine,
        baseRevision: revision, hunkFingerprint, ...anchorContext(shortRows, side, line, endLine),
        createdAt: new Date().toISOString(), body: draftBody.trim(),
      };
    if (await updateComments(editing ? comments.map((c) => c.id === next.id ? next : c) : [...comments, next])) {
      setNotice('');
      cancelDraft();
    }
  };

  const closeSend = () => { if (!sending) { setSendOpen(false); setError(''); } };

  /** Records that the agent has the comments; on failure Send turns into Retry saving. */
  const recordSent = async (next: DiffComment[]) => {
    const failed = await saveComments(next);
    if (failed) {
      setUnsavedSent(next);
      setError(`Sent to ${destination}, but could not record that the comments were sent. ${failed} Select Retry saving.`);
      return false;
    }
    setUnsavedSent(null);
    return true;
  };

  const sendFeedback = async () => {
    if (sending || saving) return;
    setSending(true);
    setError('');
    setNotice('');
    try {
      if (unsavedSent) {
        // The agent already has these; only record that they were sent.
        await recordSent(unsavedSent);
        return;
      }
      if (!feedbackText || !canSend) return;
      // Every agent's chat takes messages up to the desktop's prompt limit.
      if (feedbackText.length > 100_000) {
        setError('This review is too long to send as one message. Resolve or delete some comments, or shorten them, then send again.');
        return;
      }
      // The same batch to the same chat gets the same id, so a retry after a lost reply is not delivered twice.
      const snapshot = new TextEncoder().encode(JSON.stringify([startNew ? `new:${agentId}:${pickedNewModel}` : targetId, batch.map((comment) => {
        const anchor = anchors.get(comment.id);
        return [comment.id, comment.file, comment.side, anchor?.line ?? comment.line, anchor?.endLine ?? comment.endLine, anchor?.status, comment.quote, comment.body, comment.sentAt];
      })]));
      const digest = new Uint8Array(await crypto.subtle.digest('SHA-256', snapshot));
      const id = 'review-' + Array.from(digest.slice(0, 16), (byte) => byte.toString(16).padStart(2, '0')).join('');
      let opened = '';
      if (startNew && newChat) {
        opened = await newChat.start(agentId, feedbackText, id, pickedNewModel || undefined);
      } else if (!onSendFeedback || !await onSendFeedback(feedbackText, id, targetId)) {
        setError('Could not send review comments because the chat did not accept the message. Check the chat for its error, then send again.');
        return;
      }
      setSendOpen(false);
      const count = plural(batch.length, 'comment');
      if (!await recordSent(markSent(comments, new Set(batch.map((comment) => comment.id)), new Date().toISOString()))) return;
      setNotice(`Sent ${count} to ${destination}. Resolve each one once it is fixed; open comments go again with the next send.`);
      if (opened && newChat) newChat.open(opened);
    } catch (cause) {
      setError('Could not send review comments. ' + (cause instanceof Error ? cause.message : 'The chat did not respond.') + ' Check the chat before sending again.');
    } finally {
      setSending(false);
    }
  };

  const lineButton = (side: DiffSide, line: number | null, label: string | number) => {
    if (line == null) return <span className="diff-ln" />;
    const hunkFingerprint = commentable.get(lineKey(side, line));
    if (readOnlyReason || !hunkFingerprint) return <span className="diff-ln">{label}</span>;
    const anchor = { side, line, hunkFingerprint };
    return <button type="button" className="diff-ln-btn" aria-label={'Comment on ' + side + ' line ' + line}
      data-review-line={line} data-review-side={side} data-review-hunk={hunkFingerprint}
      disabled={!ready || busy}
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

  const foldRow = (fold: FoldItem, key: number) => {
    const waiting = !fold.loaded && fullHere?.state === 'loading';
    const unavailable = !fold.loaded && (fullHere?.state === 'too-large' || fullHere?.state === 'old-desktop');
    const lines = fold.count === null ? '' : `${fold.count} unchanged ${fold.count === 1 ? 'line' : 'lines'}`;
    const label = waiting ? 'Loading unchanged lines...'
      : unavailable ? (lines ? lines + ' not shown' : 'Rest of the file not shown')
        : fold.count === null ? 'Show the rest of the file' : 'Show ' + lines;
    return (
      <div key={key} className="diff-fold">
        <button type="button" className="diff-fold-btn" disabled={waiting || unavailable}
          title={unavailable && fullHere && 'message' in fullHere ? fullHere.message : undefined} onClick={() => openFold(fold)}>
          <Icon name="chevronDown" size={14} />
          <span>{label}</span>
        </button>
        {fold.header && <span className="diff-fold-header">{fold.header}</span>}
      </div>
    );
  };

  /** One review comment: under its line, or in the strip when its line is gone or in another file. */
  const commentCard = (comment: DiffComment, inStrip: boolean) => {
    const anchor = anchors.get(comment.id);
    const outdated = anchor?.status === 'outdated';
    const known = anchor && !outdated && anchor.status !== 'unknown';
    const line = known ? anchor.line : comment.line;
    const endLine = known ? anchor.endLine : comment.endLine;
    const where = `${comment.side === 'old' ? 'Old' : 'New'} line${endLine ? 's' : ''} ${line}${endLine ? '–' + endLine : ''}`;
    const canOpen = inStrip && !outdated && comment.file !== live.file && !!onSelectChange && list.some((c) => c.file === comment.file);
    return (
      <article key={comment.id} className={`diff-comment${comment.resolved ? ' is-resolved' : ''}`}
        aria-label={`Comment on ${inStrip && comment.file !== live.file ? comment.file + ', ' : ''}${where.toLowerCase()}`}>
        <div className="diff-comment-meta">
          <b className="grow">{inStrip && comment.file !== live.file ? `${comment.file} · ` : ''}{where}</b>
          {outdated && <em className="diff-stale-badge">Outdated</em>}
          {comment.resolved && <em className="diff-comment-tag icon-badge" title="Resolved"><Icon name="check" size={13} /><span className="sr-only">Resolved</span></em>}
          {!comment.resolved && comment.sentAt && <em className="diff-comment-tag icon-badge" title={'Sent to the agent ' + new Date(comment.sentAt).toLocaleString()}><Icon name="send" size={13} /><span className="sr-only">Sent</span></em>}
        </div>
        <p className="diff-comment-body">{comment.body}</p>
        {outdated && comment.quote !== undefined && <>
          <p className="diff-comment-note small">The code under this comment changed. It was:</p>
          <pre className="diff-comment-quote">{comment.quote}</pre>
        </>}
        <div className="diff-comment-actions">
          {canOpen && <button type="button" className="btn ghost sm" onClick={() => showComment(comment, anchor)}>Open file</button>}
          <button type="button" className="btn sm" disabled={busy} onClick={() => void updateComments(setResolved(comments, comment.id, !comment.resolved))}>{comment.resolved ? 'Reopen' : 'Resolve'}</button>
          {!readOnlyReason && <button type="button" className="icon-btn" aria-label={`Edit comment: ${where}`} title="Edit" disabled={busy} onClick={() => openDraft(comment, comment)}><Icon name="pencil" size={15} /></button>}
          <button type="button" className="icon-btn danger" aria-label={`Delete comment: ${where}`} title="Delete" disabled={busy} onClick={() => void updateComments(comments.filter((c) => c.id !== comment.id))}><Icon name="trash" size={15} /></button>
        </div>
      </article>
    );
  };

  /** Comments under an item: full width inline; under their own side in Side by side. */
  const inlineComments = (index: number) => {
    const here = inlineAt.get(index);
    if (!here) return null;
    if (mode === 'split') {
      return <div className="diff-sbs-comments">
        {here.map((comment) => <div key={comment.id} className={`diff-sbs-slot is-${comment.side}`}>{commentCard(comment, false)}</div>)}
      </div>;
    }
    return <div className="diff-inline-comments">{here.map((comment) => commentCard(comment, false))}</div>;
  };

  const rowClass = (index: number, base: string) => {
    const k = changeOf[index];
    return base + (k >= 0 && k === current ? ' is-current' : '');
  };

  const renderRow = (item: DiffItem, idx: number) => {
    const changeMark = changeOf[idx] >= 0 && starts[changeOf[idx]] === idx ? { 'data-change': changeOf[idx] } : {};
    if (item.kind === 'fold') return foldRow(item, idx);
    if (item.kind === 'hunk') {
      return mode === 'split'
        ? <div key={idx} className="diff-sbs-hunk">{item.text}</div>
        : <div key={idx} className="diff-row hunk"><span className="diff-ln" aria-hidden="true" /><span className="diff-code">{item.text}</span></div>;
    }
    if (item.kind === 'line') {
      const row = item.row;
      const side: DiffSide = row.type === 'del' ? 'old' : 'new';
      const line = row.type === 'del' ? row.oldLine : row.newLine;
      const commented = line != null && commentedLines.has(lineKey(side, line));
      return (
        <div key={idx} {...changeMark} data-line={line != null ? lineKey(side, line) : undefined}
          className={rowClass(idx, `diff-row ${row.type === 'add' ? 'ins' : row.type === 'del' ? 'rem' : ''}${commented ? ' has-comment' : ''}`)}>
          {lineButton(side, line, (row.oldLine ?? '') + ' / ' + (row.newLine ?? ''))}
          <span className="diff-code">{row.type === 'add' ? `+${row.text}` : row.type === 'del' ? `-${row.text}` : ` ${row.text}`}</span>
        </div>
      );
    }
    const { left, right } = item;
    const leftKey = left?.type === 'del' && left.oldLine != null ? lineKey('old', left.oldLine) : undefined;
    const rightKey = right?.newLine != null ? lineKey('new', right.newLine) : undefined;
    return (
      <div key={idx} {...changeMark} className={rowClass(idx, 'diff-sbs-row')}>
        <div className={`diff-sbs-cell${left?.type === 'del' ? ' rem' : ''}${leftKey && commentedLines.has(leftKey) ? ' has-comment' : ''}`} data-line={leftKey}>
          {left && <>
            {left.type === 'del' ? lineButton('old', left.oldLine, left.oldLine ?? '') : <span className="diff-ln">{left.oldLine ?? ''}</span>}
            <span className="diff-code">{left.text}</span>
          </>}
        </div>
        <div className={`diff-sbs-cell${right?.type === 'add' ? ' ins' : ''}${rightKey && commentedLines.has(rightKey) ? ' has-comment' : ''}`} data-line={rightKey}>
          {right && <>
            {lineButton('new', right.newLine, right.newLine ?? '')}
            <span className="diff-code">{right.text}</span>
          </>}
        </div>
      </div>
    );
  };

  const renderItem = (item: DiffItem, idx: number) => {
    const under = inlineComments(idx);
    return under ? <Fragment key={idx}>{renderRow(item, idx)}{under}</Fragment> : renderRow(item, idx);
  };

  const changeLabel = starts.length === 0
    ? (whitespaceOnly ? 'Only whitespace changed' : 'No changes')
    : current < 0 ? plural(starts.length, 'change') : `Change ${Math.min(current, starts.length - 1) + 1} of ${starts.length}`;
  const prevChange = stepChange(starts.length, current, -1);
  const nextChange = stepChange(starts.length, current, 1);

  const stripCounts = (() => {
    const outdated = elsewhere.filter((c) => anchors.get(c.id)?.status === 'outdated').length;
    const otherFiles = elsewhere.filter((c) => anchors.get(c.id)?.status !== 'outdated' && c.file !== live.file).length;
    const hidden = elsewhere.length - outdated - otherFiles;
    return [
      outdated > 0 && plural(outdated, 'outdated comment'),
      otherFiles > 0 && `${plural(otherFiles, 'comment')} in other files`,
      hidden > 0 && `${plural(hidden, 'comment')} on lines not shown`,
    ].filter(Boolean).join(' · ');
  })();

  const viewOptions: ViewOption[] = [
    { kind: 'radio', label: 'Inline', checked: mode === 'inline', onSelect: () => setMode('inline') },
    { kind: 'radio', label: 'Side by side', checked: mode === 'split', onSelect: () => setMode('split') },
    { kind: 'check', label: 'Hide unchanged lines', checked: collapse, onSelect: () => setCollapse(!collapse), group: true },
    { kind: 'check', label: 'Ignore whitespace', checked: ignoreWs, onSelect: () => setIgnoreWs(!ignoreWs) },
    { kind: 'check', label: 'Wrap lines', checked: wrap, onSelect: () => setWrap(!wrap) },
  ];

  const sendLabel = unsavedSent ? 'Retry saving' : startNew ? 'Start a new chat' : targetList.length > 1 || !targetChat?.owner ? 'Send' : 'Send to agent';

  return (
    <section ref={pane} className={`panel diff-pane${wrap ? ' is-wrapped' : ''}`} style={{ width }} aria-label={`Changes in ${change.file}`}
      onKeyDown={(e) => keyHandler.current(e)}>
      <header className="diff-head">
        {layoutControl}
        <span className="diff-title grow ellipsis" title={change.git?.oldPath ? `${change.git.oldPath} -> ${change.file}` : change.file}>
          <b>{change.file.split('/').pop()}</b>{' '}
          <span className="faint">
            {change.git?.oldPath ? `${change.git.oldPath} -> ${change.file}` : change.file}
          </span>
        </span>
        <div className="diff-navs">
          {list.length > 1 && onSelectChange && (
            <div className="diff-nav" role="group" aria-label="Changed files">
              <button type="button" className="icon-btn" aria-label="Previous file" aria-keyshortcuts={keys('previous-file').aria} title={`Previous file${keys('previous-file').title}`} disabled={!hasPrev} onClick={() => stepFile(-1)}>
                <Icon name="back" size={14} />
              </button>
              <span className="meta diff-file-count">File {currentIndex + 1} of {list.length}</span>
              <button type="button" className="icon-btn" aria-label="Next file" aria-keyshortcuts={keys('next-file').aria} title={`Next file${keys('next-file').title}`} disabled={!hasNext} onClick={() => stepFile(1)}>
                <Icon name="forward" size={14} />
              </button>
            </div>
          )}
          <div className="diff-nav diff-change-nav" role="group" aria-label="Changes in this file">
            <button type="button" className="icon-btn" aria-label="Previous change" aria-keyshortcuts={`${keys('previous-change').aria ?? ''} Shift+F7`.trim()} title={`Previous change${keys('previous-change').title}`} disabled={prevChange === null} onClick={() => stepTo(-1)}>
              <Icon name="chevronUp" size={14} />
            </button>
            <span className="meta diff-change-count">{changeLabel}</span>
            <button type="button" className="icon-btn" aria-label="Next change" aria-keyshortcuts={`${keys('next-change').aria ?? ''} F7`.trim()} title={`Next change${keys('next-change').title}`} disabled={nextChange === null} onClick={() => stepTo(1)}>
              <Icon name="chevronDown" size={14} />
            </button>
          </div>
          <span className="diff-stat" title={`${change.added} added, ${change.removed} removed`}>
            <span className="add">+{change.added}</span> <span className="del">-{change.removed}</span>
          </span>
        </div>
        <ViewMenu options={viewOptions} />
        <button type="button" className="icon-btn" aria-label="Close diff" onClick={onClose}><Icon name="close" size={16} /></button>
      </header>

      {(readOnlyReason || reviewNote) && <p className="diff-review-note small" role="note">{readOnlyReason || reviewNote}</p>}

      {comments.length > 0 && (
        <div className="diff-feedback-bar diff-review-bar" role="group" aria-label="Review">
          <span className="grow small diff-review-count">
            <b>{summary.open}</b> open{summary.outdated > 0 && ` · ${summary.outdated} outdated`}
          </span>
          {summary.resolved > 0 && (
            <button type="button" className="btn ghost sm" aria-pressed={showResolved} title={showResolved ? 'Hide resolved comments' : 'Show resolved comments'} onClick={() => setShowResolved((v) => !v)}>
              {summary.resolved} resolved
            </button>
          )}
          {showResolved && summary.resolved > 0 && (
            <button type="button" className="btn ghost sm" disabled={busy} onClick={() => void updateComments(comments.filter((c) => !c.resolved))}>Delete resolved</button>
          )}
          {canSend && !startNew && (targetList.length > 1 || !targetChat?.owner) && <>
            <span className="small faint diff-send-to" aria-hidden="true">Send to</span>
            <Select className="diff-target" aria-label="Send review to" value={targetId} disabled={busy} onValueChange={setTarget}>
              {targetList.map((t) => (
                <SelectOption key={t.id} value={t.id}>{t.owner ? `${t.title} (this chat)` : t.agent ? `${t.title} · ${agentName(t.agent)}` : t.title}</SelectOption>
              ))}
            </Select>
          </>}
          {(canSend || unsavedSent) && (
            <button type="button" className="btn primary sm" disabled={sending || saving || (batch.length === 0 && !unsavedSent)}
              onClick={() => { if (unsavedSent) void sendFeedback(); else { setError(''); setSendOpen(true); } }}>
              {sending && !sendOpen ? 'Saving...' : sendLabel}
            </button>
          )}
        </div>
      )}

      {error && !draftAnchor && !sendOpen && <p className="diff-feedback-bar" role="alert">{error}</p>}
      <Toast of={toast} />

      {draftAnchor && createPortal(
        <dialog ref={editor} className="modal flow-sheet review-comment-sheet" aria-labelledby="review-comment-title" onCancel={(e) => { e.preventDefault(); if (!saving) cancelDraft(); }}
          onClick={(event) => { if (!saving && clickedDialogBackdrop(event)) cancelDraft(); }}>
          <header className="modal-head"><h2 id="review-comment-title">{editing ? 'Edit review comment' : 'Add review comment'}</h2></header>
          <form className="st-subpanel diff-comment-form" onSubmit={(e) => { e.preventDefault(); void saveComment(); }}>
            <p className="small">{editing?.file ?? live.file} · {draftAnchor.side} {draftAnchor.line}{draftAnchor.endLine ? '–' + draftAnchor.endLine : ''}</p>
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

      {sendOpen && createPortal(
        <dialog ref={sendSheet} className="modal flow-sheet review-comment-sheet review-send-sheet" aria-labelledby="review-send-title"
          onCancel={(e) => { e.preventDefault(); closeSend(); }}
          onClick={(event) => { if (clickedDialogBackdrop(event)) closeSend(); }}>
          <header className="modal-head"><h2 id="review-send-title">{startNew ? 'Start a new chat with these comments' : `Send review to ${destination}`}</h2></header>
          <form className="st-subpanel diff-comment-form" onSubmit={(e) => { e.preventDefault(); void sendFeedback(); }}>
            {startNew && newChat ? <>
              <p className="small">No other Noyce chat is open in this project. A new chat starts in {newChat.folder} with these {plural(batch.length, 'comment')} as its first message.</p>
              <label className="diff-send-agent">Agent
                <Select aria-label="Agent" value={agentId} disabled={sending} onValueChange={(next) => { setNewAgent(next); setNewModel(''); }}>
                  {newChat.agents.map((a) => <SelectOption key={a.id} value={a.id}>{a.name}</SelectOption>)}
                </Select>
              </label>
              <label className="diff-send-agent">Model
                <Select aria-label="Model" value={pickedNewModel} disabled={sending} onValueChange={setNewModel}>
                  <SelectOption value="">Default (agent&apos;s own)</SelectOption>
                  {newAgentModels.map((m) => <SelectOption key={m.id} value={m.id}>{m.name}</SelectOption>)}
                </Select>
              </label>
            </> : (
              <p className="small">{plural(batch.length, 'open comment')} go{batch.length === 1 ? 'es' : ''} to {targetChat?.owner ? 'the agent in this chat' : `${targetChat?.title ?? 'the chat'}${targetChat?.agent ? ` (${agentName(targetChat.agent)})` : ''}`} as one message.</p>
            )}
            <p className="small faint">The message:</p>
            <pre className="diff-feedback-preview" aria-label="Feedback preview">{feedbackText}</pre>
            {error && <p role="alert">{error}</p>}
            <div className="row-actions">
              <button type="button" className="btn sm" disabled={sending} onClick={closeSend}>Cancel</button>
              <button type="submit" className="btn primary sm" disabled={sending || !feedbackText}>
                {sending ? (startNew ? 'Starting...' : 'Sending...') : startNew ? 'Start chat' : `Send ${plural(batch.length, 'comment')}`}
              </button>
            </div>
          </form>
        </dialog>, document.body,
      )}

      <div className="diff-body" ref={body} tabIndex={0} role="region"
        aria-label={`Diff lines of ${change.file.split('/').pop()}. Press n or p for the next or previous change, j or k for the next or previous file.`}>
        <FileSelection root={body} path={live.file} />
        {elsewhere.length > 0 && (
          <details className="diff-elsewhere" open={stripOpen} onToggle={(e) => setStripOpen(e.currentTarget.open)}>
            <summary><Icon name="chevronRight" size={14} /><span>{stripCounts}</span></summary>
            <div className="diff-elsewhere-list">{elsewhere.map((comment) => commentCard(comment, true))}</div>
          </details>
        )}
        {change.git?.binary ? (
          change.state === 'deleted'
          ? <p className="ov-empty" style={{ padding: 16 }}>Binary file deleted. A line diff is not available.</p>
          : <OpenExternalFile source={source} sessionId={sessionId} path={change.file} what="Binary file changed. A line diff is not available. Noyce can't show this file type here." compact />
        ) : shortRows.length === 0 ? (
          <p className="ov-empty" style={{ padding: 16 }}>Diff is unavailable or too large to display inline.</p>
        ) : (
          <>
            {whitespaceOnly && <p className="ov-empty diff-ws-note">Only whitespace changed in this file. Turn off Ignore whitespace in View to see it.</p>}
            {fullHere && 'message' in fullHere && (fullHere.state === 'error' || !collapse) && (
              <p className="diff-fold-note small" role="status">{fullHere.message}</p>
            )}
            {mode === 'inline'
              ? <div className="diff-lines">{items.map(renderItem)}</div>
              : <div className="diff-sbs" role="region" aria-label="Side-by-side diff">{items.map(renderItem)}</div>}
          </>
        )}
      </div>
    </section>
  );
}
