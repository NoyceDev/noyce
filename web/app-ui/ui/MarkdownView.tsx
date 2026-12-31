// Markdown from a file (a Markdown file, or a cell of a notebook) and from an issue.

import MarkdownIt from 'markdown-it';
import { useMemo } from 'react';
import { highlightLines, isCode } from './highlight';
import { type LoadPicture, MarkdownHtml, picturesAsLinks } from './MarkdownHtml';
import { richMarkdown } from './rich-markdown';

/** Only real web addresses become links: "AGENTS.md" and "README.md" are file names, not domains. */
export function onlyWebLinks(md: MarkdownIt): void {
  (md as unknown as { linkify: { set: (options: object) => void } }).linkify.set({ fuzzyLink: false, fuzzyEmail: false, fuzzyIP: false });
}

// html: false escapes any HTML in the file, so rendering it is safe.
const md = new MarkdownIt({ html: false, linkify: true, highlight: (code, lang) => (isCode(lang, '') ? highlightLines(code, lang).join(String.fromCharCode(10)) : '') });
onlyWebLinks(md);
picturesAsLinks(md);
// Each block keeps the lines it was written on, so text selected in it can say where it is.
md.core.ruler.push('source_lines', (state) => {
  if ((state as unknown as { env: { inside?: boolean } }).env.inside) return;
  for (const token of state.tokens) if (token.map && token.nesting >= 0) token.attrSet('data-lines', `${token.map[0] + 1}-${Math.max(token.map[0] + 1, token.map[1])}`);
});
// Issue trackers keep the line breaks a person typed; files join the lines of a paragraph.
md.renderer.rules.softbreak = (_tokens, _index, _options, env) => ((env as { breaks?: boolean }).breaks ? '<br>\n' : '\n');
richMarkdown(md);

/** Markdown as it reads, with the pictures it names. `inside`: a piece of a file, whose lines are not the file's. `breaks`: every line break shows. */
export function MarkdownView({ text, onLink, picture, inside, breaks }: { text: string; onLink?: (event: React.MouseEvent) => void; picture?: LoadPicture; inside?: boolean; breaks?: boolean }) {
  const words = !picture;
  const html = useMemo(() => md.render(text, { words, inside, breaks }), [text, words, inside, breaks]);
  return <MarkdownHtml className="md file-md" html={html} picture={picture} onClick={onLink} />;
}
