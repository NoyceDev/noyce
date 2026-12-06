import assert from 'node:assert/strict';
import test from 'node:test';
import { agentSeesImages, buildAnnotationMessage, dataUrlToFile, keyStyles, noteFileName, redactMarkup, redactText, sentLabel, trimMarkup } from '../app-ui/ui/annotate.ts';

const PNG = 'data:image/png;base64,iVBORw0KGgo=';
const element = {
  id: 'n1', kind: 'element', note: 'Make this button bigger', url: 'http://localhost:3000/checkout',
  selector: 'main > form > button.cta', tagName: 'button', text: 'Place order',
  markup: '<button class="cta" type="submit">Place order</button>',
  styles: { display: 'inline-flex', position: 'static', 'font-size': '14px', margin: '0px', color: 'rgb(255, 255, 255)', 'background-color': 'rgba(0, 0, 0, 0)' },
  image: PNG,
};
const area = { id: 'n2', kind: 'area', note: 'Too much space here', url: 'http://localhost:3000/checkout', image: PNG, partial: true };

test('one message: the overall request first, then each note in order with page, element, styles, markup and picture', () => {
  const { text, images } = buildAnnotationMessage({ prompt: '  Match the new brand.  ', notes: [element, area], agent: 'claude-code', stamp: 'k3j2' });
  const order = ['Match the new brand.', '2 notes from the browser preview of http://localhost:3000/checkout', 'Note 1: Make this button bigger',
    'Element: `main > form > button.cta` with the text "Place order"', 'Styles: display: inline-flex; font-size: 14px; color: rgb(255, 255, 255)',
    '```html\n<button class="cta" type="submit">Place order</button>\n```', 'Screenshot: note-1-k3j2.png',
    'Note 2 (an area of the page): Too much space here', 'Screenshot: note-2-k3j2.png (only the part that was on screen)'];
  let at = -1;
  for (const piece of order) {
    const next = text.indexOf(piece);
    assert.ok(next > at, `${piece} comes next`);
    at = next;
  }
  assert.ok(text.startsWith('Match the new brand.'));
  assert.equal(text.includes('position: static'), false, 'default styles are left out');
  assert.deepEqual(images, [{ name: 'note-1-k3j2.png', dataUrl: PNG }, { name: 'note-2-k3j2.png', dataUrl: PNG }]);
  assert.equal(text.includes('saved as PNG files'), false, 'Claude Code looks at the pictures itself');
});

test('without an overall request no change is assumed and the note is the person\'s words; agents that may not read images are told where the files are', () => {
  const { text } = buildAnnotationMessage({ notes: [area], agent: 'generic-cli:my-tool', stamp: 's' });
  assert.ok(text.startsWith('A note from the browser preview'));
  assert.ok(text.includes("Each Note line is the person's own words."));
  assert.equal(text.includes('Please make'), false);
  assert.ok(text.includes('saved as PNG files at the paths listed under Attached files'));
  assert.equal(agentSeesImages('codex'), true);
  assert.equal(agentSeesImages('generic-cli:my-tool'), false);
});

test('a note without a picture says so instead of naming a missing file', () => {
  const { text, images } = buildAnnotationMessage({ notes: [{ ...element, image: undefined }], agent: 'codex', stamp: 's' });
  assert.deepEqual(images, []);
  assert.ok(text.includes('Screenshot: none, the spot could not be captured.'));
});

test('markup never carries typed values, passwords, text-area contents, scripts or secrets', () => {
  const markup = '<form><input name="email" value="me@example.com"><input type="password" value="hunter22"><input type="submit" value="Sign in">'
    + '<textarea name="bio">my private notes</textarea><script>var key = 1</script>'
    + '<a href="/cb?token=abcdef123456">x</a><meta content="sk-proj-AAAAAAAAAAAAAAAAAAAAAAAA"></form>';
  const clean = redactMarkup(markup);
  for (const leaked of ['me@example.com', 'hunter22', 'my private notes', 'var key', 'abcdef123456', 'sk-proj-AAAA']) assert.equal(clean.includes(leaked), false, leaked);
  assert.ok(clean.includes('value="Sign in"'), 'button labels stay');
  assert.ok(clean.includes('<input name="email">'));
  assert.equal(redactText('Authorization: Bearer abcdefghijklmnop1234'), 'Authorization: Bearer [redacted]');
  assert.equal(redactText('ghp_abcdefghijklmnopqrstuvwxyz0123'), '[redacted]');
  assert.equal(redactText('class="btn primary"'), 'class="btn primary"', 'ordinary markup is untouched');
});

test('long markup is cut and marked, and code fences inside it cannot end the block', () => {
  const long = `<div>${'a'.repeat(3000)}</div>`;
  const cut = trimMarkup(long);
  assert.ok(cut.length <= 1210);
  assert.ok(cut.endsWith('... (cut)'));
  const { text } = buildAnnotationMessage({ notes: [{ ...element, markup: '<pre>```</pre>' }], agent: 'codex', stamp: 's' });
  assert.equal(text.match(/```/g).length, 2);
});

test('the page address in the message is redacted too', () => {
  const { text } = buildAnnotationMessage({ notes: [{ ...area, url: 'http://localhost:3000/?access_token=abc123def456' }], agent: 'codex', stamp: 's' });
  assert.equal(text.includes('abc123def456'), false);
});

test('helpers: picture names, styles line, files and toast wording', () => {
  assert.equal(noteFileName(0, 'k3-j2!'), 'note-1-k3j2.png');
  assert.equal(keyStyles({ display: 'block', border: '0px none rgb(0, 0, 0)', opacity: '1' }), 'display: block');
  const file = dataUrlToFile(PNG, 'note-1.png');
  assert.equal(file.name, 'note-1.png');
  assert.equal(file.type, 'image/png');
  assert.equal(file.size, 8);
  assert.equal(sentLabel(3, 'Claude Code', 'send', false), 'Sent 3 notes to Claude Code');
  assert.equal(sentLabel(1, 'Codex', 'send', true), 'Queued 1 note for Codex. It goes in after its current turn.');
  assert.equal(sentLabel(2, 'Codex', 'fill', false), 'Put 2 notes in the message box. Check them, then send.');
});
