declare module 'markdown-it' {
  interface Options { html?: boolean; linkify?: boolean; breaks?: boolean; typographer?: boolean; highlight?: (code: string, lang: string) => string }
  interface Token { type: string; content: string; map: [number, number] | null; nesting: -1 | 0 | 1; attrGet(name: string): string | null; attrSet(name: string, value: string): void }
  type RenderRule = (tokens: Token[], index: number, options: Options, env: unknown, renderer: Renderer) => string;
  interface Renderer { rules: Record<'fence' | 'code_block' | 'code_inline' | 'image', RenderRule> }
  export default class MarkdownIt {
    constructor(options?: Options);
    renderer: Renderer;
    core: { ruler: { push(name: string, rule: (state: { tokens: Token[] }) => void): void } };
    utils: { escapeHtml(value: string): string };
    render(src: string, env?: object): string;
  }
}
