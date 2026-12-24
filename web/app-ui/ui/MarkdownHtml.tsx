// Rendered Markdown with the pictures it names. This page may not open a file by its path, so a
// picture starts as a link to its file and is drawn once the computer has sent it. One that cannot
// be loaded stays a link, and one on the web is never fetched by itself.
import type MarkdownIt from 'markdown-it';
import { useEffect, useMemo, useRef } from 'react';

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
  return <div ref={box} className={className} dangerouslySetInnerHTML={inner} onClick={onClick} />;
}
