import test from 'node:test';
import assert from 'node:assert/strict';
import { downloadLinks } from './check-download-links.mjs';

test('finds release and downloads-page links in markdown and HTML, and nothing else', () => {
  const markdown = [
    '<p><a href="https://github.com/NoyceDev/noyce/releases/latest">Download</a> <a href="https://noyce.dev/docs">Docs</a></p>',
    '| **Windows** | [Noyce-Setup.exe](https://github.com/NoyceDev/noyce/releases/latest/download/Noyce-Setup.exe) |',
    '| **macOS** | from the [downloads page](https://noyce.dev/downloads) |',
    '[Discord](https://discord.gg/x) [again](https://noyce.dev/downloads)',
  ].join('\n');
  assert.deepEqual(downloadLinks(markdown), [
    'https://github.com/NoyceDev/noyce/releases/latest',
    'https://github.com/NoyceDev/noyce/releases/latest/download/Noyce-Setup.exe',
    'https://noyce.dev/downloads',
  ]);
});
