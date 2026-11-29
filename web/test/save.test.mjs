import assert from 'node:assert/strict';
import test from 'node:test';

const { dataUrlToBlob, downloadName } = await import(new URL('../app-ui/ui/save.ts', import.meta.url));

test('a data address turns into a file without being fetched', async () => {
  const png = dataUrlToBlob('data:image/png;base64,iVBORw0KGgo=');
  assert.equal(png.type, 'image/png');
  assert.deepEqual([...new Uint8Array(await png.arrayBuffer())].slice(0, 4), [0x89, 0x50, 0x4e, 0x47]);
  const text = dataUrlToBlob('data:text/plain,hello%20there');
  assert.equal(await text.text(), 'hello there');
  assert.equal(dataUrlToBlob('https://example.com/x.png'), null);
});

test('a download name is safe and gets an extension from the type when it has none', () => {
  assert.equal(downloadName('Image 3', 'image/png'), 'Image 3.png');
  assert.equal(downloadName('notes.md', 'text/plain'), 'notes.md');
  const unsafe = 'a/b' + String.fromCharCode(92) + 'c:d*e.txt';
  assert.equal(downloadName(unsafe, 'text/plain'), 'a_b_c_d_e.txt');
  assert.equal(downloadName('', 'image/jpeg'), 'file.jpg');
  assert.equal(downloadName('scan', 'application/pdf'), 'scan.pdf');
});
