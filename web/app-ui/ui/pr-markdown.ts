// Renders a pull request description. HTML in the text is escaped, and links are drawn as plain
// underlined text (never navigable) so a description cannot send the console anywhere.
import MarkdownIt from 'markdown-it';

const md = new MarkdownIt({ html: false, linkify: false, breaks: true });
type Token = { attrGet: (name: string) => string | null; content: string };
type Rules = Record<string, (tokens: Token[], index: number) => string>;
const rules = md.renderer.rules as unknown as Rules;
rules.link_open = (tokens, index) => {
  const href = tokens[index].attrGet('href') ?? '';
  return `<span class="md-link" title="${md.utils.escapeHtml(href)}">`;
};
rules.link_close = () => '</span>';
rules.image = (tokens, index) => `<span class="md-link">${md.utils.escapeHtml(tokens[index].content || 'image')}</span>`;

export function renderPrMarkdown(text: string): string {
  return md.render(text.slice(0, 200_000));
}
