// What the desktop read in a document (Word, PowerPoint, Excel, the words of a PDF), drawn: a
// text, one slide or page at a time with its notes, or a sheet as a grid. Every format has the same
// shape (crates/core/src/document.rs), so a new one needs nothing here. Nothing is parsed here and
// everything is shown as text: a file cannot put a link, a script or a web address in this page.

import { type ReactNode, useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { bytes, reason } from './format';
import { highlightLines } from './highlight';
import { Icon } from './Icon';
import { ImageViewer } from './ImageViewer';
import { MarkdownView } from './MarkdownView';
import { Select, SelectOption } from './Select';
import { columnName } from './send-to-agent';
import { LoadError, SkRows } from './Skeleton';

type Run = string | { change: 'inserted' | 'deleted'; by: string; text: string };
interface Aside { kind: 'comment' | 'footnote' | 'notes' | 'header' | 'footer' | 'field'; by?: string; on?: string; text: string }
interface Cell { column: number; text?: Run[]; formula?: string; across?: number; down?: number; asides?: Aside[] }
interface Row { number: number; cells: Cell[] }
type Block = { asides?: Aside[] } & (
  | { type: 'heading'; level: number; text: Run[] }
  | { type: 'text'; text: Run[] }
  | { type: 'item'; level: number; ordered: boolean; text: Run[] }
  | { type: 'table'; title: string; rows: Row[] }
  | { type: 'code'; title: string; language: string; text: string }
  | { type: 'markdown'; text: string }
  | { type: 'file'; name: string; entry: string; size?: number }
  | { type: 'picture'; alt: string; entry: string }
);
interface Column { name: string; holds?: string }
interface Part { kind: 'text' | 'page' | 'slide' | 'sheet' | 'table'; name: string; hidden?: boolean; columns?: Column[]; /** Rows in the file, when more than Noyce read. */ rows?: number; grid?: Row[]; blocks: Block[]; asides?: Aside[]; from: number; total: number }
interface Fact { group: string; name: string; value: string }
interface Doc { notes: string[]; facts: Fact[]; parts: Part[] }

/** Asks the desktop for a piece of the document, a picture inside it (`''` is the file itself), or lines of a long text. */
export type ReadDocument = (ask: { part?: number; from?: number; picture?: string; text?: true; find?: string; inside?: string[] }) => Promise<{ document?: unknown; picture?: unknown; window?: unknown }>;

const size = (part: Part) => (part.grid?.length || part.blocks.length);
/** `part` with the rows or blocks that come after what is there. */
const joined = (part: Part, more: Part): Part => (more.from === 0 ? more : { ...part, grid: [...(part.grid ?? []), ...(more.grid ?? [])], blocks: [...part.blocks, ...more.blocks] });

const NAMES: Record<Aside['kind'], string> = { comment: 'Comment', footnote: 'Footnote', notes: 'Speaker notes', header: 'Page header', footer: 'Page footer', field: 'Form field' };

function Words({ runs = [] }: { runs?: Run[] }) {
  return runs.map((run, i) => {
    if (typeof run === 'string') return run;
    const added = run.change === 'inserted';
    const Mark = added ? 'ins' : 'del';
    return <Mark key={i} title={`${added ? 'Added' : 'Deleted'}${run.by && ` by ${run.by}`}`}>{run.text}</Mark>;
  });
}

function Beside({ asides, changes = [] }: { asides: Aside[]; changes?: Run[] }) {
  const marked = changes.filter((run) => typeof run !== 'string');
  if (!asides.length && !marked.length) return null;
  return (
    <div className="doc-beside">
      {marked.map((run, i) => <p key={`c${i}`}><b>{run.change === 'inserted' ? 'Added' : 'Deleted'}{run.by && ` by ${run.by}`}</b> {run.text}</p>)}
      {asides.map((it, i) => (
        <p key={i} data-kind={it.kind}><b>{NAMES[it.kind]}{it.kind !== 'comment' && it.on ? ` ${it.on}` : ''}{it.by && ` by ${it.by}`}</b>{it.kind === 'comment' && it.on && <span className="faint"> on {it.on}</span>} {it.text}</p>
      ))}
    </div>
  );
}

/** A sheet with its column letters and row numbers, a data table with its column names, or a table in a text. */
function Grid({ rows, sheet = false, title, names }: { rows: Row[]; sheet?: boolean; title: string; names?: Column[] }) {
  const all = rows.flatMap((row) => row.cells);
  const last = Math.min(200, Math.max(names?.length || 1, ...all.map((it) => it.column + (sheet ? 0 : it.across ?? 0))));
  // Places a merged cell lies over: nothing is drawn there.
  const covered = new Set<string>();
  const columns = Array.from({ length: last }, (_, i) => i + 1);
  return (
    <div className="doc-table" role="region" aria-label={title} tabIndex={0}>
      <table>
        {sheet && <thead><tr><td />{columns.map((column) => <th key={column} scope="col">{names ? <><b>{names[column - 1]?.name}</b>{names[column - 1]?.holds && <span>{names[column - 1].holds}</span>}</> : columnName(column)}</th>)}</tr></thead>}
        <tbody>{rows.map((row, at) => {
          const cells = new Map(row.cells.map((cell) => [cell.column, cell]));
          return (
            <tr key={row.number}>
              {sheet && <th scope="row">{row.number}</th>}
              {columns.map((column) => {
                if (covered.has(`${column}:${row.number}`)) return null;
                const cell = cells.get(column);
                const across = Math.min(cell?.across ?? 0, last - column);
                // Only the rows that are here: empty ones are left out.
                const under = cell?.down ? rows.slice(at + 1).filter((it) => it.number <= row.number + cell.down!) : [];
                if (across || under.length) for (const it of [row, ...under]) for (let c = column; c <= column + across; c += 1) covered.add(`${c}:${it.number}`);
                return (
                  <td key={column} data-cell={sheet ? `${column}:${row.number}` : undefined} colSpan={across + 1} rowSpan={under.length + 1} data-comment={cell?.asides?.length ? '' : undefined}>
                    <Words runs={cell?.text} />
                    {cell?.formula && <span className="doc-formula">{cell.text?.length ? ' ' : 'Not worked out yet '}{cell.formula}</span>}
                  </td>
                );
              })}
            </tr>
          );
        })}</tbody>
      </table>
    </div>
  );
}

/** A picture in the document, fetched when it comes into view. */
function Picture({ alt, entry, read, onOpen }: { alt: string; entry: string; read: ReadDocument; onOpen: (picture: { src: string; entry: string }) => void }) {
  const place = useRef<HTMLDivElement>(null);
  const [src, setSrc] = useState('');
  const [failed, setFailed] = useState('');
  useEffect(() => {
    let live = true;
    const observer = new IntersectionObserver(([it]) => {
      if (!it.isIntersecting) return;
      observer.disconnect();
      read({ picture: entry })
        .then((reply) => { if (live) setSrc(String(reply.picture)); })
        .catch((error: unknown) => { if (live) setFailed(reason(error, 'It could not be loaded.')); });
    }, { root: place.current?.closest('.doc-page'), rootMargin: '400px 0px' });
    if (place.current) observer.observe(place.current);
    return () => { live = false; observer.disconnect(); };
  }, [entry, read]);
  const name = alt || 'Picture without a description';
  return (
    <div ref={place} className="doc-picture">
      {src && !failed && <button type="button" title="Open this picture" onClick={() => onOpen({ src, entry })}><img src={src} alt={name} onError={() => setFailed('Browsers cannot show this kind.')} /></button>}
      <p className="faint">{failed ? `Picture: ${name}. ${failed}` : alt}</p>
    </div>
  );
}

/** A file inside this one, in an archive or attached to an email. */
interface Entered { name: string; entry: string }

function BlockView({ block, read, onOpen, onEnter, onLink }: { block: Block; read: ReadDocument; onEnter: (file: Entered) => void; onLink: (event: React.MouseEvent) => void; onOpen: (picture: { src: string; entry: string }) => void }) {
  let body: ReactNode;
  let asides = block.asides ?? [];
  if (block.type === 'heading') body = <div className="doc-heading" role="heading" aria-level={Math.min(block.level + 1, 6)} data-level={Math.min(block.level, 4)}><Words runs={block.text} /></div>;
  else if (block.type === 'item') body = <div className="doc-item" style={{ marginLeft: `${1.2 + block.level * 1.4}em` }} data-ordered={block.ordered || undefined}><Words runs={block.text} /></div>;
  else if (block.type === 'text') body = <p><Words runs={block.text} /></p>;
  else if (block.type === 'file') {
    body = <button type="button" className="doc-file" title={`Open ${block.name}`} onClick={() => onEnter(block)}><Icon name="file" size={14} /><span className="grow">{block.name}</span>{block.size != null && <span className="faint small">{bytes(block.size)}</span>}</button>;
  } else if (block.type === 'markdown') body = <MarkdownView text={block.text} onLink={onLink} inside />;
  else if (block.type === 'code') {
    body = <div className="doc-code">{block.title && <p className="doc-caption">{block.title}</p>}<pre tabIndex={0} role="region" aria-label={block.title || 'Code'}><code dangerouslySetInnerHTML={{ __html: highlightLines(block.text, block.language).join('\n') }} /></pre></div>;
  } else if (block.type === 'picture') body = <Picture {...block} read={read} onOpen={onOpen} />;
  else {
    asides = block.rows.flatMap((row) => row.cells.flatMap((cell) => cell.asides ?? []));
    body = <>{block.title && <p className="doc-caption">{block.title}</p>}<Grid rows={block.rows} title={block.title || 'Table'} /></>;
  }
  return <div className="doc-block"><div className="doc-words">{body}</div><Beside asides={asides} changes={'text' in block && typeof block.text !== 'string' ? block.text : []} /></div>;
}

/** Without a chat to open them in, links do nothing. */
const stay = (event: React.MouseEvent) => event.preventDefault();

/** Shows what `read` finds in the file. `tools` go in the bar at the top. */
export function DocumentView({ path, name, read, tools, onLink = stay, within }: { path: string; name: string; read: ReadDocument; tools?: ReactNode; /** Which file inside the one at `path` this is. */ within?: string[]; onLink?: (event: React.MouseEvent) => void }) {
  const [doc, setDoc] = useState<Doc | null>(null);
  const [at, setAt] = useState(0);
  const [failed, setFailed] = useState('');
  const [busy, setBusy] = useState(false);
  const [picture, setPicture] = useState<{ src: string; entry: string } | null>(null);
  const [entered, setEntered] = useState<Entered | null>(null);
  const inside = useMemo<ReadDocument>(() => (ask) => read({ ...ask, inside: [entered?.entry ?? '', ...(ask.inside ?? [])] }), [read, entered]);
  const page = useRef<HTMLDivElement>(null);
  const asked = useRef(new Set<string>());

  const load = useCallback((ask: { part?: number; from?: number }) => {
    setBusy(true);
    setFailed('');
    read(ask).then((reply) => {
      const next = reply.document as Doc;
      setDoc((old) => (old && ask.part != null
        ? { ...old, parts: old.parts.map((part, i) => (i === ask.part ? joined(part, next.parts[i] ?? part) : part)) }
        : next));
    }).catch((error: unknown) => {
      asked.current.delete(String(ask.part));
      setFailed(reason(error, 'The desktop did not answer.'));
    }).finally(() => setBusy(false));
  }, [read]);
  useEffect(() => { asked.current.clear(); setDoc(null); setAt(0); setPicture(null); setEntered(null); load({}); }, [load]);

  const part = doc?.parts[at];
  // A long file comes in pieces: this one is not here yet.
  const empty = part && at > 0 && !size(part) && !part.asides?.length;
  useEffect(() => {
    if (!empty || asked.current.has(String(at))) return;
    asked.current.add(String(at));
    load({ part: at });
  }, [empty, at, load]);
  const go = (to: number) => { window.getSelection()?.removeAllRanges(); setAt(to); page.current?.scrollTo({ top: 0, left: 0 }); };

  if (!doc || !part) {
    return (
      <div className="doc-view">
        {tools && <div className="doc-bar">{tools}</div>}
        {failed ? <div className="ov-empty"><LoadError what={name} reason={failed} recovery="Choose Retry, or open the file in another app." onRetry={() => load({})} compact /></div>
          : <div className="doc-page" role="status" aria-label={doc ? 'This file is empty.' : `Reading ${name}`}>{doc ? 'This file is empty.' : <SkRows n={8} icon={false} />}</div>}
      </div>
    );
  }
  if (entered) {
    return <DocumentView path={path} name={entered.name} read={inside} within={[...(within ?? []), entered.name]} onLink={onLink}
      tools={<button type="button" className="btn" onClick={() => setEntered(null)}><Icon name="back" size={14} /> {name}</button>} />;
  }
  if (picture) {
    return (
      <div className="doc-view">
        <div className="doc-bar"><button type="button" className="btn" onClick={() => setPicture(null)}>Back to {name}</button></div>
        <ImageViewer src={picture.src} alt={picture.entry.split('/').pop() || name} path={[path, ...(within ?? []), picture.entry].filter(Boolean).join('/')} onEscape={() => setPicture(null)} autoFocus />
      </div>
    );
  }

  const table = part.kind === 'table';
  const sheet = part.kind === 'sheet' || table;
  const here = size(part);
  const asides = part.asides ?? [];
  const label = (it: Part) => `${it.name || name}${it.hidden ? ' (hidden)' : ''}`;
  const groups = [...new Set(doc.facts.map((fact) => fact.group))];
  const what = part.kind === 'page' ? 'page' : part.kind;
  return (
    <div className="doc-view">
      {(tools || doc.parts.length > 1) && <div className="doc-bar">
        {tools && within && tools}
        {doc.parts.length > 1 && <>
          <button type="button" className="icon-btn" aria-label={`Previous ${what}`} title={`Previous ${what}`} disabled={at === 0} onClick={() => go(at - 1)}><Icon name="chevronLeft" size={16} /></button>
          <Select aria-label={`Choose a ${what}`} value={String(at)} onValueChange={(value) => go(Number(value))}>
            {doc.parts.map((it, i) => <SelectOption key={i} value={String(i)}>{label(it)}</SelectOption>)}
          </Select>
          <button type="button" className="icon-btn" aria-label={`Next ${what}`} title={`Next ${what}`} disabled={at === doc.parts.length - 1} onClick={() => go(at + 1)}><Icon name="chevronRight" size={16} /></button>
          <span className="faint small">{at + 1} of {doc.parts.length}</span>
        </>}
        {!within && <><span className="grow" />{tools}</>}
      </div>}
      <div ref={page} className="doc-page" role="region" aria-label={`${name}, ${label(part)}`} tabIndex={0} data-kind={part.kind}
        data-page={part.kind === 'page' ? at + 1 : undefined}
        data-place={[...(within ?? []), part.kind === 'slide' ? `slide ${at + 1}` : sheet && part.name ? `${part.kind} ${part.name}` : ''].filter(Boolean).join(', ') || undefined}>
        {doc.notes.map((note) => <p key={note} className="doc-note" role="note">{note}</p>)}
        {at === 0 && groups.map((group) => (
          <details key={group} className="doc-facts"><summary>{group}</summary>
            {doc.facts.filter((fact) => fact.group === group).map((fact, i) => {
              const to = doc.parts.findIndex((it) => it.name.toLowerCase() === fact.value);
              return <p key={i}>{to >= 0 ? <button type="button" className="link-btn" onClick={() => go(to)}>{fact.name}</button> : fact.name} <span className="faint">{fact.value}</span></p>;
            })}
          </details>
        ))}
        {part.hidden && <p className="doc-note">This {what} is hidden in the file.</p>}
        <Beside asides={asides.filter((it) => it.kind === 'header')} />
        {sheet && Boolean(part.grid?.length || part.columns?.length) && <Grid rows={part.grid ?? []} sheet title={label(part)} names={part.columns} />}
        {part.rows != null && here >= part.total && <p className="faint">Showing the first {part.total.toLocaleString('en')} of {part.rows.toLocaleString('en')} rows. The agent can read the rest from the file.</p>}
        {table && !part.grid?.length && <p className="faint">This table has no rows.</p>}
        {sheet && <Beside asides={part.grid?.flatMap((row) => row.cells.flatMap((cell) => cell.asides ?? [])) ?? []} />}
        {part.blocks.map((block, i) => <BlockView key={`${at}-${i}`} block={block} read={read} onOpen={setPicture} onEnter={setEntered} onLink={onLink} />)}
        {!here && !asides.length && !table && <p className="faint">{busy ? 'Loading...' : `Nothing to read on this ${what === 'text' ? 'page' : what}.`}</p>}
        {failed && <LoadError what="the rest" reason={failed} recovery="Choose Retry." onRetry={() => load({ part: at, from: here })} compact />}
        {here > 0 && here < part.total && <p className="doc-more"><span className="faint">{sheet ? `Showing ${here} of ${part.total} rows that are not empty.` : `Showing the first ${here} of ${part.total} pieces.`}</span> <button type="button" className="btn" disabled={busy} onClick={() => load({ part: at, from: here })}>{busy ? 'Loading...' : 'Show more'}</button></p>}
        <Beside asides={asides.filter((it) => it.kind !== 'header')} />
      </div>
    </div>
  );
}
