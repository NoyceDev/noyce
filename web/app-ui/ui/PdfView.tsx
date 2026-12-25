// A PDF, drawn by pdf.js on this device: its text can be selected and an area of a page sent to
// the agent. The library is served by Noyce (/vendor) and loaded the first time a PDF is opened;
// it runs no scripts from the file and fetches nothing.

import { type ReactNode, useEffect, useRef, useState } from 'react';
import { Icon } from './Icon';
import { AreaPicker, useCanSendArea } from './SendToAgent';
import { LoadError, SkImage } from './Skeleton';

type PdfLib = typeof import('pdfjs-dist');
type Pdf = import('pdfjs-dist').PDFDocumentProxy;
type Shape = { w: number; h: number };

let library: Promise<PdfLib> | null = null;
function loadLibrary(): Promise<PdfLib> {
  library ??= (import(/* webpackIgnore: true */ `${location.origin}/vendor/pdf.min.mjs`) as Promise<PdfLib>).then((lib) => {
    lib.GlobalWorkerOptions.workerSrc = '/vendor/pdf.worker.min.mjs';
    return lib;
  }).catch((error: unknown) => { library = null; throw error; });
  return library;
}

const bytesOf = (dataUrl: string) => Uint8Array.from(atob(dataUrl.slice(dataUrl.indexOf(',') + 1)), (c) => c.charCodeAt(0));

/** `tools` go at the end of the bar. */
export function PdfView({ path, name, src, tools }: { path: string; name: string; src: string; tools?: ReactNode }) {
  const scroller = useRef<HTMLDivElement>(null);
  const [pdf, setPdf] = useState<{ lib: PdfLib; doc: Pdf; pages: Shape[] } | null>(null);
  const [failed, setFailed] = useState('');
  const [attempt, setAttempt] = useState(0);
  const [width, setWidth] = useState(0);
  const [zoom, setZoom] = useState(1);
  const [selecting, setSelecting] = useState(false);
  const canSend = useCanSendArea();

  useEffect(() => {
    let live = true;
    let doc: Pdf | null = null;
    setPdf(null);
    setFailed('');
    setSelecting(false);
    void (async () => {
      const lib = await loadLibrary();
      doc = await lib.getDocument({ data: bytesOf(src), useSystemFonts: true, enableXfa: false, stopAtErrors: false }).promise;
      const pages: Shape[] = [];
      for (let n = 1; n <= doc.numPages && live; n += 1) {
        const { width: w, height: h } = (await doc.getPage(n)).getViewport({ scale: 1 });
        pages.push({ w, h });
      }
      if (live) setPdf({ lib, doc, pages });
    })().catch((cause: unknown) => {
      if (!live) return;
      const why = (cause as { name?: string } | null)?.name;
      setFailed(why === 'PasswordException' ? 'it is protected with a password' : why === 'InvalidPDFException' ? 'the file is damaged or is not a PDF' : 'the PDF viewer could not open it');
    });
    return () => { live = false; void doc?.loadingTask.destroy(); };
  }, [src, attempt]);

  useEffect(() => {
    const el = scroller.current;
    if (!el) return undefined;
    const measure = () => setWidth(el.clientWidth);
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  const widest = Math.max(1, ...(pdf?.pages.map((page) => page.w) ?? []));
  const scale = (Math.min(Math.max(width - 24, 1), 900) / widest) * zoom;
  return (
    <div className="pdf-viewer">
      <div ref={scroller} className="pdf-scroll" role="region" aria-label={`${name}, ${pdf ? `${pdf.pages.length} ${pdf.pages.length === 1 ? 'page' : 'pages'}` : 'loading'}`} tabIndex={0}>
        {failed ? <div className="ov-empty"><LoadError what="this PDF" reason={failed} recovery="Choose Retry, or open the file in another app." onRetry={() => setAttempt((n) => n + 1)} compact /></div>
          : !pdf || !width ? <div className="ov-empty"><SkImage w={160} h={220} /></div>
          : pdf.pages.map((shape, i) => (
            <PdfPage key={i} lib={pdf.lib} doc={pdf.doc} number={i + 1} shape={shape} scale={scale} path={path} selecting={selecting} onSelected={() => setSelecting(false)} />
          ))}
      </div>
      {failed && tools && <div className="img-tools">{tools}</div>}
      {pdf && <div className="img-tools" role="toolbar" aria-label="Zoom">
        <button type="button" className="icon-btn" aria-label="Zoom out" title="Zoom out" disabled={zoom <= 0.5} onClick={() => setZoom((z) => z / 1.25)}><Icon name="minus" size={16} /></button>
        <span className="img-percent" aria-live="polite">{Math.round(zoom * 100)}%</span>
        <button type="button" className="icon-btn" aria-label="Zoom in" title="Zoom in" disabled={zoom >= 4} onClick={() => setZoom((z) => z * 1.25)}><Icon name="plus" size={16} /></button>
        <button type="button" className="img-chip" title="Fit to width" onClick={() => setZoom(1)}>Fit</button>
        {canSend && <>
          <span className="img-sep" aria-hidden="true" />
          <button type="button" className="img-chip" aria-pressed={selecting} title="Select part of a page and send it to the agent" onClick={() => { window.getSelection()?.removeAllRanges(); setSelecting((on) => !on); }}><Icon name="area" size={15} />Select area</button>
        </>}
        {tools}
      </div>}
    </div>
  );
}

/** One page: drawn when it comes near the view, with its text laid over it to select. */
function PdfPage({ lib, doc, number, shape, scale, path, selecting, onSelected }: { lib: PdfLib; doc: Pdf; number: number; shape: Shape; scale: number; path: string; selecting: boolean; onSelected: () => void }) {
  const holder = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const words = useRef<HTMLDivElement>(null);
  const [near, setNear] = useState(false);
  const [drawn, setDrawn] = useState<Shape | null>(null);
  useEffect(() => {
    const el = holder.current;
    if (!el) return undefined;
    const observer = new IntersectionObserver(([entry]) => setNear(entry.isIntersecting), { root: el.closest('.pdf-scroll'), rootMargin: '800px 0px' });
    observer.observe(el);
    return () => observer.disconnect();
  }, []);
  useEffect(() => {
    const surface = canvas.current;
    const text = words.current;
    if (!near || !surface || !text) return undefined;
    let live = true;
    let stop = () => {};
    void (async () => {
      const page = await doc.getPage(number);
      if (!live) return;
      // Sharp on any screen, and an area cut out of it is readable. Phones draw nothing at all above
      // about 16 million pixels, so a page zoomed far in is a little softer instead.
      const most = Math.sqrt(16_000_000 / (shape.w * shape.h));
      const viewport = page.getViewport({ scale: Math.min(scale * Math.max(2, window.devicePixelRatio || 1), most) });
      surface.width = Math.floor(viewport.width);
      surface.height = Math.floor(viewport.height);
      const task = page.render({ canvas: surface, viewport });
      text.replaceChildren();
      const layer = new lib.TextLayer({ textContentSource: page.streamTextContent(), container: text, viewport: page.getViewport({ scale }) });
      stop = () => { task.cancel(); layer.cancel(); };
      await Promise.all([task.promise, layer.render()]);
      if (live) setDrawn({ w: surface.width, h: surface.height });
    })().catch(() => { /* cancelled by a zoom or a scroll; the next pass draws it */ });
    return () => { live = false; stop(); setDrawn(null); };
  }, [near, doc, lib, number, scale, shape]);
  return (
    <div ref={holder} className="pdf-page" data-page={number} style={{ width: shape.w * scale, height: shape.h * scale, ['--total-scale-factor' as string]: scale }}>
      <canvas ref={canvas} aria-hidden="true" />
      <div ref={words} className="pdf-text" />
      {selecting && drawn && <AreaPicker path={path} page={number} natural={drawn} picture={() => canvas.current} autoFocus={number === 1} onDone={onSelected} />}
    </div>
  );
}
