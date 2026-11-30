declare module 'markdown-it' {
  interface Options { html?: boolean; linkify?: boolean; breaks?: boolean; typographer?: boolean; highlight?: (code: string, lang: string) => string }
  interface Token { type: string; content: string }
  type RenderRule = (tokens: Token[], index: number, options: Options, env: unknown, renderer: Renderer) => string;
  interface Renderer { rules: Record<'fence' | 'code_block' | 'code_inline', RenderRule> }
  export default class MarkdownIt {
    constructor(options?: Options);
    renderer: Renderer;
    utils: { escapeHtml(value: string): string };
    render(src: string): string;
  }
}
