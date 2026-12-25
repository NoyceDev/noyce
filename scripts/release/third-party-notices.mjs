#!/usr/bin/env node
// Write the release THIRD_PARTY_NOTICES.html: cargo-about's Rust notices (about.hbs) followed by
// the licenses of the web files the console bundles (xterm.js, its fit addon, the chat Markdown
// renderer, pdf.js and the fonts). CI runs this for every packaged build; it needs cargo-about
// (`cargo install cargo-about --locked --features cli`).
//
// Usage: node scripts/release/third-party-notices.mjs <output.html>
import { execFileSync } from 'node:child_process';
import { mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../../', import.meta.url));

// The same escape as apps/desktop/desktop-notices.cjs; the page is UTF-8.
export const htmlEncode = (text) => String(text).replace(/[&<>"']/g, (char) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[char]);

const trimLines = (text) => text.split('\n').map((line) => line.trimEnd()).join('\n');

// Appends the bundled web licenses to cargo-about's output and trims trailing whitespace.
export function releaseNotices(rustNotices, repoRoot = root) {
  const read = (...parts) => readFileSync(path.join(repoRoot, 'web/public', ...parts), 'utf8');
  const fonts = readdirSync(path.join(repoRoot, 'web/public/fonts'))
    .filter((name) => name.endsWith('-LICENSE.txt'))
    .sort()
    .map((name) => `<h2>${path.basename(name, '.txt')}</h2><pre>${htmlEncode(read('fonts', name))}</pre>`);
  return trimLines(rustNotices
    + `<h2>xterm.js 6.0.0 (MIT)</h2><pre>${htmlEncode(read('vendor', 'XTERM-LICENSE.txt'))}</pre>`
    + `<h2>xterm addon-fit 0.11.0 (MIT)</h2><pre>${htmlEncode(read('vendor', 'XTERM-FIT-LICENSE.txt'))}</pre>`
    + `<h2>Chat Markdown renderer</h2><pre>${htmlEncode(read('vendor', 'MARKDOWN-LICENSE.txt'))}</pre>`
    + `<h2>pdf.js (Apache-2.0)</h2><pre>${htmlEncode(read('vendor', 'PDFJS-LICENSE.txt'))}</pre>`
    + `<h2>KaTeX and its fonts (MIT)</h2><pre>${htmlEncode(read('vendor', 'KATEX-LICENSE.txt'))}</pre>`
    + `<h2>Mermaid (MIT) and what it includes</h2><pre>${htmlEncode(read('vendor', 'MERMAID-LICENSE.txt'))}</pre>`
    + fonts.join('\n'));
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    const [output] = process.argv.slice(2);
    if (!output || process.argv.length !== 3) throw new Error('Usage: node scripts/release/third-party-notices.mjs <output.html>');
    const work = mkdtempSync(path.join(os.tmpdir(), 'noyce-notices-'));
    try {
      const rust = path.join(work, 'rust.html');
      execFileSync('cargo', ['about', 'generate', 'about.hbs', '--output-file', rust], { cwd: root, stdio: 'inherit' });
      writeFileSync(path.resolve(output), releaseNotices(readFileSync(rust, 'utf8')));
    } finally {
      rmSync(work, { recursive: true, force: true, maxRetries: 5, retryDelay: 500 });
    }
    console.log(`Wrote ${output}`);
  } catch (error) {
    console.error(error instanceof Error ? error.message : 'Third-party notices generation failed.');
    process.exitCode = 1;
  }
}
