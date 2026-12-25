// A file as Noyce shows it, by kind, with Select to agent over all of it. The one place that
// draws a file's contents: the file pane and the preview before a chat both use it. A new kind of
// file goes in VIEWERS here and in SELECTS (send-to-agent.ts); neither compiles without the other.

import { type ReactNode, type RefObject, useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { DocumentView, type ReadFile } from './DocumentView';
import { reason } from './format';
import { highlightLines } from './highlight';
import { ImageViewer } from './ImageViewer';
import { MediaView } from './MediaView';
import type { LoadPicture } from './MarkdownHtml';
import { MarkdownView } from './MarkdownView';
import { PdfView } from './PdfView';
import { type FileKind, SELECTS } from './send-to-agent';
import { type EditorPick, FileSelection } from './SendToAgent';
import { LoadError, SkImage } from './Skeleton';
import { TextWindow } from './TextWindow';

/** A file's text with line numbers and syntax colors, like an editor shows it. */
function CodeView({ text, language, path }: { text: string; language: string; path: string }) {
  const lines = useMemo(() => highlightLines(text, language, path), [text, language, path]);
  return (
    <div className="code-view" role="region" aria-label={`${path.split(/[\\/]/).pop() || 'File'} contents`} tabIndex={0} style={{ ['--gutter' as string]: `${String(lines.length).length + 1}ch` }}>
      {lines.map((html, i) => <div key={i} className="cl" data-line={i + 1}><span className="ln" aria-hidden="true">{i + 1}</span><code dangerouslySetInnerHTML={{ __html: html || ' ' }} /></div>)}
    </div>
  );
}

/** A page from a file. Its scripts and forms are off; Noyce only reads what is selected in it. */
function PageView({ name, text }: { name: string; text: string }) {
  const frame = useRef<HTMLIFrameElement>(null);
  // Selecting happens inside the frame: tell the bar outside, which listens on this page. The page
  // is there before its pictures are, so this does not wait for the whole of it to load.
  useEffect(() => {
    let wait = 0;
    const listen = () => {
      const inside = frame.current?.contentDocument;
      if (inside?.URL !== 'about:srcdoc') { wait = requestAnimationFrame(listen); return; }
      const changed = () => document.dispatchEvent(new Event('selectionchange'));
      inside.addEventListener('selectionchange', changed);
      inside.addEventListener('scroll', changed, { passive: true, capture: true });
      inside.addEventListener('pointerdown', () => frame.current?.dispatchEvent(new PointerEvent('pointerdown', { button: 0, bubbles: true })));
      inside.addEventListener('pointerup', () => window.dispatchEvent(new PointerEvent('pointerup')));
      inside.addEventListener('keydown', (event) => {
        const same = new KeyboardEvent('keydown', { key: event.key, code: event.code, ctrlKey: event.ctrlKey, metaKey: event.metaKey, shiftKey: event.shiftKey, altKey: event.altKey, bubbles: true, cancelable: true });
        if (frame.current && !frame.current.dispatchEvent(same)) event.preventDefault();
      });
      changed(); // Something may be selected already.
    };
    listen();
    return () => cancelAnimationFrame(wait);
  }, [text]);
  // allow-same-origin without allow-scripts: nothing in the page can run, and this page can read its selection.
  return <iframe key={text} ref={frame} className="file-frame file-page" title={name} srcDoc={text} sandbox="allow-same-origin" />;
}

/** A PDF as its pages look, or the words Noyce reads in it: what an agent gets. */
function PdfFile({ file, read }: { file: ShownFile; read?: ReadFile }) {
  const [words, setWords] = useState(!file.dataUrl);
  const tools = read && file.dataUrl && (
    <button type="button" className="img-chip" aria-pressed={words} title={words ? 'Show the pages as they look' : 'Show the words Noyce reads in this PDF'} onClick={() => setWords(!words)}>Text</button>
  );
  if (words && read) return <DocumentView path={file.path} name={file.name} read={read} tools={tools} />;
  return file.dataUrl && <PdfView path={file.path} name={file.name} src={file.dataUrl} tools={tools} />;
}

/** A picture browsers do not draw, or a very large one: the desktop makes a copy they can. */
function MadePicture({ file, read, onEscape }: { file: ShownFile; read: ReadFile; onEscape?: () => void }) {
  const [src, setSrc] = useState('');
  const [failed, setFailed] = useState('');
  const load = useCallback(() => {
    let live = true;
    setFailed('');
    read({ picture: '' })
      .then((reply) => { if (live) setSrc(String(reply.picture)); })
      .catch((error: unknown) => { if (live) setFailed(reason(error, 'The desktop did not answer.')); });
    return () => { live = false; };
  }, [read]);
  useEffect(load, [load]);
  if (failed) return <div className="ov-empty"><LoadError what={file.name} reason={failed} recovery="" onRetry={load} compact /></div>;
  return src ? <ImageViewer src={src} alt={file.name} path={file.path} onEscape={onEscape} /> : <SkImage label={`Opening ${file.name}`} />;
}

export interface ShownFile { path: string; name: string; kind: string; language: string; dataUrl?: string; truncated?: boolean }
type Viewer = (file: ShownFile, text: string | null | undefined, more: { onLink?: (event: React.MouseEvent) => void; picture?: LoadPicture; read?: ReadFile; onEscape?: () => void }) => ReactNode;

const code: Viewer = (file, text, { read }) => (file.truncated && read
  ? <TextWindow path={file.path} name={file.name} language={file.language} read={read} />
  : text != null && <CodeView text={text} language={file.language} path={file.path} />);
const words: Viewer = (file, _text, { read, onLink }) => read && <DocumentView path={file.path} name={file.name} read={read} onLink={onLink} />;
const picture: Viewer = (file, _text, { read, onEscape }) => (file.dataUrl
  ? <ImageViewer src={file.dataUrl} alt={file.name} path={file.path} onEscape={onEscape} />
  : read && <MadePicture file={file} read={read} onEscape={onEscape} />);
const VIEWERS: Record<FileKind, Viewer> = {
  text: code,
  code,
  json: code,
  csv: (file, text, more) => words(file, text, more) || code(file, text, more),
  other: code,
  markdown: (_file, text, { onLink, picture: load }) => text != null && <MarkdownView text={text} onLink={onLink} picture={load} />,
  html: (file, text) => text != null && <PageView name={file.name} text={text} />,
  image: picture,
  svg: picture,
  pdf: (file, _text, { read }) => (file.dataUrl || read) && <PdfFile key={file.path} file={file} read={read} />,
  document: words,
  video: (file, _text, { read }) => <MediaView key={file.path} file={file} read={read} />,
  audio: (file, _text, { read }) => <MediaView key={file.path} file={file} read={read} />,
  binary: words,
};

/**
 * The contents of `file`, or `otherwise` when Noyce cannot show it. `children` replaces the viewer
 * (the editor, a picture out of a group) and keeps the selection.
 */
export function FileContents({ file, text, asCode = false, onLink, picture: load, read, onEscape, otherwise, note, editor, children }: {
  file: ShownFile;
  text?: string | null;
  /** Shows the file's text rather than what it draws; for a picture, the words in it. */
  asCode?: boolean;
  onLink?: (event: React.MouseEvent) => void;
  /** Loads the pictures a Markdown file names. */
  picture?: LoadPicture;
  /** Asks the desktop what a document says or a video shows. Left out before the file is sent: only the desktop reads it. */
  read?: ReadFile;
  onEscape?: () => void;
  otherwise: ReactNode;
  /** Said with the lines, such as that the text has edits not saved yet. */
  note?: string;
  editor?: RefObject<EditorPick | null>;
  children?: ReactNode;
}) {
  const root = useRef<HTMLDivElement>(null);
  const kind = file.kind in SELECTS ? (file.kind as FileKind) : 'other';
  // Selected text of another file must not linger over this one.
  useEffect(() => () => { window.getSelection()?.removeAllRanges(); }, [file.path]);
  const shown = children ?? ((!asCode ? VIEWERS[kind] : kind === 'svg' || kind === 'image' ? words : code)(file, text, { onLink, picture: load, read, onEscape }) || null);
  if (!shown) return otherwise;
  return (
    <><div ref={root} className="file-body">
      {shown}
      <FileSelection root={root} path={file.path} language={file.language} note={note} editor={editor} />
    </div>{kind === 'binary' && otherwise}</>
  );
}
