// Syntax colors for code in the file viewer and in chat code blocks. A small tokenizer for the
// languages agents write most (comments, strings, numbers, keywords, constants, types, calls), with
// no dependency and no network. Output is escaped HTML, one string per line.

type Family = 'c' | 'python' | 'shell' | 'json' | 'yaml' | 'toml' | 'css' | 'html' | 'sql' | 'plain';

const KEYWORDS: Record<string, string[]> = {
  js: ['const', 'let', 'var', 'function', 'return', 'if', 'else', 'for', 'while', 'do', 'switch', 'case', 'break', 'continue', 'default', 'new', 'delete', 'typeof', 'instanceof', 'in', 'of', 'class', 'extends', 'import', 'export', 'from', 'as', 'async', 'await', 'yield', 'try', 'catch', 'finally', 'throw', 'type', 'interface', 'enum', 'implements', 'public', 'private', 'protected', 'readonly', 'static', 'get', 'set', 'void', 'keyof', 'declare', 'namespace', 'abstract', 'satisfies'],
  rust: ['fn', 'let', 'mut', 'pub', 'crate', 'mod', 'use', 'struct', 'enum', 'impl', 'trait', 'for', 'in', 'if', 'else', 'match', 'loop', 'while', 'return', 'break', 'continue', 'as', 'where', 'move', 'ref', 'const', 'static', 'unsafe', 'async', 'await', 'dyn', 'type', 'extern', 'super'],
  go: ['func', 'var', 'const', 'type', 'struct', 'interface', 'map', 'chan', 'go', 'defer', 'return', 'if', 'else', 'for', 'range', 'switch', 'case', 'default', 'break', 'continue', 'package', 'import', 'select', 'fallthrough', 'goto'],
  c: ['int', 'long', 'short', 'char', 'float', 'double', 'void', 'unsigned', 'signed', 'struct', 'union', 'enum', 'typedef', 'static', 'const', 'extern', 'return', 'if', 'else', 'for', 'while', 'do', 'switch', 'case', 'break', 'continue', 'default', 'sizeof', 'class', 'public', 'private', 'protected', 'new', 'delete', 'namespace', 'using', 'template', 'virtual', 'override', 'import', 'package', 'extends', 'implements', 'interface', 'final', 'throws', 'throw', 'try', 'catch', 'finally', 'var', 'val', 'fun', 'when', 'object', 'is'],
  python: ['def', 'class', 'return', 'if', 'elif', 'else', 'for', 'while', 'in', 'not', 'and', 'or', 'is', 'import', 'from', 'as', 'with', 'try', 'except', 'finally', 'raise', 'pass', 'break', 'continue', 'lambda', 'yield', 'global', 'nonlocal', 'async', 'await', 'assert', 'del', 'match', 'case'],
  shell: ['if', 'then', 'else', 'elif', 'fi', 'for', 'in', 'do', 'done', 'while', 'case', 'esac', 'function', 'return', 'export', 'local', 'echo', 'cd', 'exit', 'set', 'unset', 'param', 'foreach'],
  sql: ['select', 'from', 'where', 'and', 'or', 'not', 'insert', 'into', 'values', 'update', 'set', 'delete', 'create', 'table', 'index', 'drop', 'alter', 'join', 'left', 'right', 'inner', 'outer', 'on', 'group', 'by', 'order', 'limit', 'as', 'distinct', 'having', 'union', 'primary', 'key', 'references', 'null', 'default', 'exists', 'with', 'returning'],
};
const LITERALS = new Set(['true', 'false', 'null', 'undefined', 'None', 'True', 'False', 'nil', 'self', 'Self', 'this', 'super', 'NaN', 'Infinity']);

/** Which tokenizer and keywords a file uses, from its language name or extension. */
function detect(language: string, path: string): { family: Family; keywords: Set<string> } {
  const ext = (path.split('.').pop() || '').toLowerCase();
  const lang = (language || ext).toLowerCase();
  const pick = (family: Family, words: string[] = []) => ({ family, keywords: new Set(words) });
  if (/^(javascript|typescript|js|jsx|ts|tsx|mjs|cjs|mts|cts)$/.test(lang) || ['js', 'jsx', 'ts', 'tsx', 'mjs', 'cjs'].includes(ext)) return pick('c', KEYWORDS.js);
  if (lang === 'rust' || ext === 'rs') return pick('c', KEYWORDS.rust);
  if (lang === 'go' || ext === 'go') return pick('c', KEYWORDS.go);
  if (/^(c|cpp|c\+\+|h|hpp|cc|java|kotlin|kt|kts|swift|cs|csharp|scala|dart|php)$/.test(lang)) return pick('c', KEYWORDS.c);
  if (lang === 'python' || ext === 'py') return pick('python', KEYWORDS.python);
  if (/^(bash|sh|shell|zsh|powershell|ps1|psm1|fish|bat|cmd)$/.test(lang)) return pick('shell', KEYWORDS.shell);
  if (lang === 'json' || ext === 'json' || ext === 'jsonl') return pick('json');
  if (lang === 'yaml' || lang === 'yml' || ext === 'yaml' || ext === 'yml') return pick('yaml');
  if (lang === 'toml' || ext === 'toml' || ext === 'ini') return pick('toml');
  if (/^(css|scss|less)$/.test(lang)) return pick('css');
  if (/^(html|xml|svg|vue|svelte)$/.test(lang)) return pick('html');
  if (lang === 'sql' || ext === 'sql') return pick('sql', KEYWORDS.sql);
  return pick('plain');
}

const escape = (text: string) => text.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');

/** One combined pattern per family; each alternative is a named token kind. */
function pattern(family: Family): RegExp {
  const num = String.raw`(?<n>\b(?:0[xX][\da-fA-F_]+|\d[\d_]*(?:\.\d[\d_]*)?(?:[eE][+-]?\d+)?)\b)`;
  const id = String.raw`(?<i>\b[A-Za-z_$][\w$]*\b)`;
  const dq = String.raw`"(?:[^"\\\n]|\\.)*"?`;
  const sq = String.raw`'(?:[^'\\\n]|\\.)*'?`;
  switch (family) {
    case 'c':
      return new RegExp(String.raw`(?<c>\/\/[^\n]*|\/\*[\s\S]*?(?:\*\/|$))|(?<s>${dq}|${sq}|\x60(?:[^\x60\\]|\\.)*\x60?)|${num}|${id}`, 'g');
    case 'python':
      return new RegExp(String.raw`(?<c>#[^\n]*)|(?<s>"""[\s\S]*?(?:"""|$)|'''[\s\S]*?(?:'''|$)|${dq}|${sq})|${num}|${id}`, 'g');
    case 'shell':
      return new RegExp(String.raw`(?<c>#[^\n]*)|(?<s>${dq}|${sq})|(?<v>\$\{?[\w@#?*!-]+\}?)|${num}|${id}`, 'g');
    case 'json':
      return new RegExp(String.raw`(?<p>"(?:[^"\\\n]|\\.)*"(?=\s*:))|(?<s>${dq})|${num}|${id}`, 'g');
    case 'yaml':
    case 'toml':
      return new RegExp(String.raw`(?<c>#[^\n]*)|(?<p>^[ \t-]*[\w.-]+(?=\s*[:=]))|(?<s>${dq}|${sq})|${num}|${id}`, 'gm');
    case 'css':
      return new RegExp(String.raw`(?<c>\/\*[\s\S]*?(?:\*\/|$))|(?<s>${dq}|${sq})|(?<p>[\w-]+(?=\s*:))|${num}|(?<v>#[\da-fA-F]{3,8}\b)|${id}`, 'g');
    case 'html':
      return new RegExp(String.raw`(?<c><!--[\s\S]*?(?:-->|$))|(?<k><\/?[\w:-]+|\/?>)|(?<s>${dq}|${sq})|(?<p>\b[\w:-]+(?==))`, 'g');
    case 'sql':
      return new RegExp(String.raw`(?<c>--[^\n]*|\/\*[\s\S]*?(?:\*\/|$))|(?<s>${sq}|${dq})|${num}|${id}`, 'gi');
    default:
      return /$^/g;
  }
}

/** The color a token gets, from the kind that matched and what it says. */
function kindOf(match: RegExpMatchArray, text: string, keywords: Set<string>, sqlCase: boolean): string | undefined {
  const g = match.groups || {};
  if (g.c) return 'c';
  if (g.s) return 's';
  if (g.n) return 'n';
  if (g.p) return 'p';
  if (g.v) return 'v';
  if (g.k) return 'k';
  const word = g.i;
  if (!word) return undefined;
  const end = (match.index ?? 0) + word.length;
  const after = text.slice(end, end + 2);
  if (keywords.has(sqlCase ? word.toLowerCase() : word)) return 'k';
  if (LITERALS.has(word)) return 'l';
  if (/^[A-Z][A-Z0-9_]{2,}$/.test(word)) return 'const';
  if (/^\s*\(/.test(after) || after.startsWith('!(')) return 'f';
  if (/^[A-Z][a-z0-9]/.test(word)) return 't';
  return undefined;
}

/** Highlights `code`, returning escaped HTML for each line (spans never cross a line). */
export function highlightLines(code: string, language = '', path = ''): string[] {
  const { family, keywords } = detect(language, path);
  const text = code.length > 400_000 ? code.slice(0, 400_000) : code;
  const lines: string[] = [''];
  const emit = (chunk: string, cls?: string) => {
    const parts = chunk.split('\n');
    parts.forEach((part, index) => {
      if (index > 0) lines.push('');
      if (part) lines[lines.length - 1] += cls ? `<span class="tk-${cls}">${escape(part)}</span>` : escape(part);
    });
  };
  if (family === 'plain') {
    emit(text);
    return lines;
  }
  const re = pattern(family);
  const sqlCase = family === 'sql';
  let last = 0;
  for (const match of text.matchAll(re)) {
    const at = match.index ?? 0;
    if (at > last) emit(text.slice(last, at));
    const value = match[0];
    const cls = kindOf(match, text, keywords, sqlCase);
    emit(value, cls);
    last = at + value.length;
  }
  if (last < text.length) emit(text.slice(last));
  return lines;
}

/** Whether a file is worth coloring (code or config), by language or extension. */
export function isCode(language: string, path: string): boolean {
  return detect(language, path).family !== 'plain';
}

/** What can go on over the end of a line, with how it ends and its color. */
const RUNS: Partial<Record<Family, [start: string, end: string, cls: string][]>> = {
  c: [['/*', '*/', 'c'], ['`', '`', 's']],
  python: [['"""', '"""', 's'], ["'''", "'''", 's']],
  css: [['/*', '*/', 'c']],
  html: [['<!--', '-->', 'c']],
  sql: [['/*', '*/', 'c']],
};

/** Where a comment or string that is already open stops in `text`, or -1 when it goes on after it. */
function stops(end: string, text: string): number {
  if (end !== '`') return text.includes(end) ? text.indexOf(end) + end.length : -1;
  const inside = text.match(/^(?:[^`\\]|\\.)*/)![0].length;
  return inside === text.length ? -1 : inside + (text[inside] === '`' ? 1 : 0);
}

/**
 * The colors of `highlightLines` for one line at a time, for the editor, which colors again only
 * what changed. `open` is what the line before left open ('' for nothing) and is given back for the next.
 */
export function lineColors(language: string, path: string): (line: string, open: string) => { tokens: { at: number; cls: string }[]; open: string } {
  const { family, keywords } = detect(language, path);
  const runs = RUNS[family] ?? [];
  const re = pattern(family);
  return (line, open) => {
    const tokens: { at: number; cls: string }[] = [];
    let last = 0;
    const going = runs.find(([start]) => start === open);
    if (going) {
      tokens.push({ at: 0, cls: going[2] });
      last = stops(going[1], line);
      if (last < 0) return { tokens, open };
    }
    const from = last;
    const rest = line.slice(from);
    for (const match of rest.matchAll(re)) {
      const at = from + (match.index ?? 0);
      if (at > last) tokens.push({ at: last, cls: '' });
      tokens.push({ at, cls: kindOf(match, rest, keywords, family === 'sql') ?? '' });
      last = at + match[0].length;
      const begun = last === line.length && runs.find(([start]) => match[0].startsWith(start));
      if (begun && stops(begun[1], match[0].slice(begun[0].length)) < 0) return { tokens, open: begun[0] };
    }
    if (last < line.length) tokens.push({ at: last, cls: '' });
    return { tokens, open: '' };
  };
}
