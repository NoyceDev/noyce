// Shared Markdown renderer for agent replies and worker reports.
// html: false escapes any HTML in agent output, so rendering it is safe.
import MarkdownIt from 'markdown-it';
import { useMemo } from 'react';
import { copyText } from './Copy';
import { highlightLines, isCode } from './highlight';
import { type LoadPicture, MarkdownHtml, picturesAsLinks } from './MarkdownHtml';

const md = new MarkdownIt({
  html: false,
  linkify: true,
  breaks: false,
  highlight: (code, lang) => (code.length <= 400_000 && isCode(lang, '') ? highlightLines(code, lang).join('\n') : ''),
});
(md as unknown as { linkify: { set: (options: object) => void } }).linkify.set({
  fuzzyLink: false,
  fuzzyEmail: false,
  fuzzyIP: false,
});
// Agents (Antigravity) link files as file:///C:/...; markdown-it refuses that scheme and left the
// Markdown as text. Chat replies accept it; a click asks the computer for the file, never navigates.
const linkCheck = md as unknown as { validateLink: (url: string) => boolean };
const validateLink = linkCheck.validateLink.bind(md);
linkCheck.validateLink = (url: string) => validateLink(url) || /^file:\/\//i.test(url.trim());
picturesAsLinks(md);
const renderInlineCode = md.renderer.rules.code_inline;
md.renderer.rules.code_inline = (tokens, index, options, env, renderer) => {
  const code = renderInlineCode(tokens, index, options, env, renderer);
  const path = tokens[index].content;
  const linkBoundary = tokens.slice(0, index).findLast((token) => token.type === 'link_open' || token.type === 'link_close');
  if (linkBoundary?.type === 'link_open') return code;
  // Inline code that is exactly one web address opens like any other web link.
  if (/^https?:\/\/[^\s`<>"]+$/i.test(path)) return `<a class="inline-url" href="${md.utils.escapeHtml(path)}">${code}</a>`;
  if (!/^[\w.@+=-]+(?:[/\\][\w.@+= -]+)*\.[a-z\d]{1,12}(?::\d+(?::\d+)?)?$/i.test(path)) return code;
  return `<a class="inline-file" data-inline-file href="${md.utils.escapeHtml(path.replace(/\\/g, '/'))}">${code}</a>`;
};
for (const rule of ['fence', 'code_block'] as const) {
  const render = md.renderer.rules[rule];
  md.renderer.rules[rule] = (tokens, index, options, env, renderer) =>
    '<div class="reply-snippet"><div class="snippet-bar"><button type="button" class="btn snippet-copy" aria-label="Copy snippet">Copy</button></div>' +
    render(tokens, index, options, env, renderer).replace(/^<pre(?=[ >])/, '<pre tabindex="0"') + '</div>';
}

/** A reply as it is drawn, for the words it shows. */
export const replyHtml = (text: string): string => md.render(text, { words: true });

export function ReplyMarkdown({ text, thought = false, className, picture }: { text: string; thought?: boolean; className?: string; /** Loads the pictures the text names; without it only their names show. */ picture?: LoadPicture }) {
  const words = !picture;
  const html = useMemo(() => md.render(text, { words }), [text, words]);
  const cls = [thought ? 'thought md' : 'md', className].filter(Boolean).join(' ');
  return <MarkdownHtml className={cls} html={html} picture={picture} onClick={(event) => {
    const target = event.target;
    if (!(target instanceof HTMLButtonElement) || !target.classList.contains('snippet-copy')) return;
    const code = target.closest('.reply-snippet')?.querySelector('pre > code');
    if (!code) return;
    void copyText(code.textContent ?? '').then((ok) => {
      const label = ok ? 'Copied' : 'Could not copy';
      target.textContent = label;
      target.setAttribute('aria-label', label);
      window.setTimeout(() => {
        target.textContent = 'Copy';
        target.setAttribute('aria-label', 'Copy snippet');
      }, 1600);
    });
  }} />;
}
