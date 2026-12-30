// Formulas and Mermaid diagrams in Markdown: where they are, and the page they stand on until they
// are drawn (rich-draw.ts). Each keeps its source in the page, so it reads as written where it
// cannot be drawn, and find, quote and copy know what was written.

import type MarkdownIt from 'markdown-it';

// The same drawings as `copy` and `check` in Icon.tsx: this page is a string, not React.
const icon = (path: string) => `<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="${path}"/></svg>`;
/** The copy button of a code block; MarkdownHtml.tsx answers it and shows the check. */
export const SNIPPET_COPY = `<button type="button" class="icon-btn copy-btn snippet-copy" aria-label="Copy snippet" title="Copy snippet">${icon('M8 8h12v12H8zM4 16V4h12')}${icon('M5 12.5l4.5 4.5L19 7')}</button>`;

/** The longest formula that is drawn; a longer one stays text. */
export const MATH_LIMIT = 4000;
const CLOSE: Record<string, string> = { $: '$', $$: '$$', '\\(': '\\)', '\\[': '\\]' };

/**
 * `$$x$$`, `\(x\)` and `$x$` in a line. A single dollar only counts when it reads as a formula:
 * it does not follow a word, has no space just inside and no word just after, so prices and
 * `$HOME` stay as written.
 */
function inlineMath(state: MarkdownIt.StateInline, silent: boolean): boolean {
  const { src, pos } = state;
  const open = src.startsWith('$$', pos) ? '$$' : src[pos] === '$' ? '$' : src.startsWith('\\(', pos) ? '\\(' : '';
  if (!open) return false;
  if (open === '$' && (/[\w$\\]/.test(src[pos - 1] ?? '') || /[\s$]/.test(src[pos + 1] ?? ' '))) return false;
  const close = CLOSE[open];
  // Only as far as a formula may reach: a long reply with many openers and no close stays quick.
  const near = src.slice(0, Math.min(state.posMax, pos + open.length + MATH_LIMIT + close.length));
  let end = near.indexOf(close, pos + open.length);
  while (end > 0 && close !== '\\)' && src[end - 1] === '\\') end = near.indexOf(close, end + 1);
  if (end < 0) return false;
  const tex = src.slice(pos + open.length, end);
  if (!tex.trim() || tex.length > MATH_LIMIT) return false;
  if (open === '$' && (/\s$/.test(tex) || tex.includes('\n') || /[\w$]/.test(src[end + 1] ?? ''))) return false;
  if (!silent) {
    const token = state.push('math_inline', 'span', 0);
    token.content = tex;
    token.markup = open;
  }
  state.pos = end + close.length;
  return true;
}

/** A formula on lines of its own, between `$$` or `\[` and `\]`. */
function blockMath(state: MarkdownIt.StateBlock, startLine: number, endLine: number, silent: boolean): boolean {
  if (state.sCount[startLine] - state.blkIndent >= 4) return false;
  const textOf = (line: number) => state.src.slice(state.bMarks[line] + state.tShift[line], state.eMarks[line]).trimEnd();
  const first = textOf(startLine);
  const open = first.startsWith('$$') ? '$$' : first.startsWith('\\[') ? '\\[' : '';
  if (!open) return false;
  const close = CLOSE[open];
  let line = startLine;
  let body = first.slice(2);
  if (body.endsWith(close)) body = body.slice(0, -2);
  else {
    if (body.includes(close)) return false;
    const lines = [body];
    for (let length = body.length; ; length += lines[lines.length - 1].length) {
      line += 1;
      if (line >= endLine || length > MATH_LIMIT) return false;
      const text = textOf(line);
      // The list or quote the formula started in has ended.
      if (text && state.sCount[line] < state.blkIndent) return false;
      if (text.endsWith(close)) { lines.push(text.slice(0, -2)); break; }
      lines.push(text);
    }
    body = lines.join('\n');
  }
  const tex = body.trim();
  if (!tex || tex.length > MATH_LIMIT) return false;
  if (silent) return true;
  const token = state.push('math_block', 'div', 0);
  token.content = tex;
  token.markup = open;
  token.map = [startLine, line + 1];
  token.block = true;
  state.line = line + 1;
  return true;
}

/** Add after the renderer's own rules: a Mermaid fence is drawn over whatever draws other fences. */
export function richMarkdown(md: MarkdownIt): void {
  const escape = md.utils.escapeHtml;
  md.inline.ruler.before('escape', 'math', inlineMath);
  md.block.ruler.before('fence', 'math_block', blockMath, { alt: ['paragraph', 'reference', 'blockquote', 'list'] });

  const math = (tag: 'span' | 'div', display: boolean, token: MarkdownIt.Token, attrs: string) => {
    const source = display && tag === 'div' ? `${token.markup}\n${token.content}\n${CLOSE[token.markup]}` : `${token.markup}${token.content}${CLOSE[token.markup]}`;
    return `<${tag} class="math${display ? ' math-display' : ''}"${attrs} data-rich="${escape(source)}" data-tex="${escape(token.content)}"><span class="rich-src">${escape(source)}</span></${tag}>`;
  };
  md.renderer.rules.math_inline = (tokens, index) => math('span', tokens[index].markup === '$$', tokens[index], '');
  md.renderer.rules.math_block = (tokens, index, _options, _env, renderer) => `${math('div', true, tokens[index], renderer.renderAttrs(tokens[index]))}\n`;

  // Only a finished fence: a reply still being written shows its code until the closing line comes.
  md.core.ruler.push('diagrams', (state) => {
    const lines = state.src.split('\n');
    for (const token of state.tokens) {
      if (token.type !== 'fence' || !token.map || !/^mermaid(\s|$)/i.test(token.info.trim())) continue;
      const last = lines[token.map[1] - 1] ?? '';
      if (token.map[1] - token.map[0] > 1 && last.replace(/^[\s>]*/, '').startsWith(token.markup)) token.meta = { diagram: true };
    }
  });
  const fence = md.renderer.rules.fence;
  md.renderer.rules.fence = (tokens, index, options, env, renderer) => {
    const token = tokens[index];
    if (!token.meta?.diagram) return fence(tokens, index, options, env, renderer);
    const source = token.content.replace(/\n+$/, '');
    const lines = token.attrGet('data-lines');
    return `<div class="reply-snippet diagram"${lines ? ` data-lines="${lines}"` : ''} data-diagram="${escape(source)}" data-rich="${escape(`\`\`\`mermaid\n${source}\n\`\`\``)}">`
      + '<div class="snippet-bar"><span class="diagram-note grow"></span>'
      + '<button type="button" class="btn diagram-source" aria-pressed="false" hidden>Source</button>'
      + '<button type="button" class="btn diagram-open" hidden>Expand</button>'
      + SNIPPET_COPY + '</div>'
      + '<div class="diagram-view" tabindex="0" role="region" aria-label="Diagram"></div>'
      + `<div class="rich-src"><pre tabindex="0"><code>${escape(token.content)}</code></pre></div></div>\n`;
  };
}
