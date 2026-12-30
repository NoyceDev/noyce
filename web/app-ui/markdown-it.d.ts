declare module 'markdown-it' {
  namespace MarkdownIt {
    interface Options { html?: boolean; linkify?: boolean; breaks?: boolean; typographer?: boolean; highlight?: (code: string, lang: string) => string }
    interface Token { type: string; content: string; markup: string; info: string; block: boolean; meta: { diagram?: boolean } | null; map: [number, number] | null; nesting: -1 | 0 | 1; attrGet(name: string): string | null; attrSet(name: string, value: string): void }
    type RenderRule = (tokens: Token[], index: number, options: Options, env: unknown, renderer: Renderer) => string;
    interface Renderer { rules: Record<'fence' | 'code_block' | 'code_inline' | 'image' | 'softbreak' | 'math_inline' | 'math_block', RenderRule>; renderAttrs(token: Token): string }
    interface StateInline { src: string; pos: number; posMax: number; push(type: string, tag: string, nesting: 0): Token }
    interface StateBlock { src: string; bMarks: number[]; eMarks: number[]; tShift: number[]; sCount: number[]; blkIndent: number; line: number; push(type: string, tag: string, nesting: 0): Token }
  }
  class MarkdownIt {
    constructor(options?: MarkdownIt.Options);
    renderer: MarkdownIt.Renderer;
    core: { ruler: { push(name: string, rule: (state: { src: string; tokens: MarkdownIt.Token[] }) => void): void } };
    inline: { ruler: { before(before: string, name: string, rule: (state: MarkdownIt.StateInline, silent: boolean) => boolean): void } };
    block: { ruler: { before(before: string, name: string, rule: (state: MarkdownIt.StateBlock, startLine: number, endLine: number, silent: boolean) => boolean, options?: { alt: string[] }): void } };
    utils: { escapeHtml(value: string): string };
    render(src: string, env?: object): string;
  }
  export default MarkdownIt;
}
