declare module 'markdown-it' {
  interface Options { html?: boolean; linkify?: boolean; breaks?: boolean; typographer?: boolean; highlight?: (code: string, lang: string) => string }
  type RenderRule = (tokens: unknown[], index: number, options: Options, env: unknown, renderer: Renderer) => string;
  interface Renderer { rules: Record<'fence' | 'code_block', RenderRule> }
  export default class MarkdownIt {
    constructor(options?: Options);
    renderer: Renderer;
    render(src: string): string;
  }
}
