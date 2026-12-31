// Rendered Markdown with the pictures, formulas and diagrams it names. This page may not open a file
// by its path, so a picture starts as a link to its file and is drawn once the computer has sent it.
// One that cannot be loaded stays a link, and one on the web is never fetched by itself.
import type MarkdownIt from 'markdown-it';
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { copyText } from './Copy';
import { Lightbox, type LightboxImage } from './Lightbox';
import { diagramPicture, drawRich } from './rich-draw';

/** Reads the picture a link names, as a data URL. */
export type LoadPicture = (href: string) => Promise<string | undefined>;

/** Draws pictures as links to their files. `env.words`: only their names, where nothing opens files. */
export function picturesAsLinks(md: MarkdownIt): void {
  const draw = md.renderer.rules.image;
  md.renderer.rules.image = (tokens, index, options, env, renderer) => {
    const href = tokens[index].attrGet('src') ?? '';
    if (/^data:image\//i.test(href)) return draw(tokens, index, options, env, renderer);
    const name = md.utils.escapeHtml(tokens[index].content || href.split(/[\\/]/).pop() || 'Picture');
    const web = /^(https?:)?\/\//i.test(href);
    const boundary = tokens.slice(0, index).findLast((token) => token.type === 'link_open' || token.type === 'link_close');
    if (boundary?.type === 'link_open' || (!web && (env as { words?: boolean }).words)) return `<span>${name}</span>`;
    return `<a href="${md.utils.escapeHtml(href)}"${web ? '' : ' data-picture'}>${name}</a>`;
  };
}

export function MarkdownHtml({ html, className, picture, onClick }: { html: string; className: string; picture?: LoadPicture; onClick?: (event: React.MouseEvent<HTMLDivElement>) => void }) {
  const box = useRef<HTMLDivElement>(null);
  const inner = useMemo(() => ({ __html: html }), [html]);
  const [zoomed, setZoomed] = useState<LightboxImage | null>(null);
  // Before the screen is painted, so what was drawn before is there again at once.
  useLayoutEffect(() => {
    const root = box.current;
    return root?.querySelector('[data-tex], [data-diagram]') ? drawRich(root) : undefined;
  }, [inner]);
  /** The buttons of a code block and a diagram, which are part of the rendered page. */
  const press = (event: React.MouseEvent<HTMLDivElement>) => {
    const target = event.target instanceof Element ? event.target.closest('button') : null;
    if (!target) { onClick?.(event); return; }
    const block = target.closest<HTMLElement>('.reply-snippet');
    if (target.classList.contains('diagram-source') && block) {
      target.setAttribute('aria-pressed', String(block.classList.toggle('show-source')));
    } else if (target.classList.contains('diagram-open') && block) {
      const dataUrl = diagramPicture(block);
      if (dataUrl) setZoomed({ name: 'Diagram', path: 'diagram.svg', dataUrl });
    } else if (target.classList.contains('snippet-copy')) {
      const code = block?.querySelector('pre > code');
      if (!code) return;
      void copyText(code.textContent ?? '').then((ok) => {
        const say = (state: string, label: string) => { target.dataset.state = state; target.title = label; target.setAttribute('aria-label', label); };
        say(ok ? 'done' : 'failed', ok ? 'Copied' : 'Could not copy');
        window.setTimeout(() => say('idle', 'Copy snippet'), 1600);
      });
    } else onClick?.(event);
  };
  useEffect(() => {
    let alive = true;
    for (const link of picture ? box.current?.querySelectorAll<HTMLAnchorElement>('a[data-picture]') ?? [] : []) {
      picture!(link.getAttribute('href') ?? '').then((src) => {
        if (!alive || !src || link.querySelector('img')) return;
        const img = document.createElement('img');
        img.alt = link.textContent ?? '';
        img.src = src;
        link.replaceChildren(img);
      }).catch(() => undefined);
    }
    return () => { alive = false; };
  }, [inner, picture]);
  return <>
    <div ref={box} className={className} dangerouslySetInnerHTML={inner} onClick={press} />
    {zoomed && <Lightbox image={zoomed} onClose={() => setZoomed(null)} />}
  </>;
}
