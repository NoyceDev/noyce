import assert from 'node:assert/strict';
import test from 'node:test';
import { deflateRawSync } from 'node:zlib';
import { register } from 'node:module';

register('./ts-resolve-hook.mjs', import.meta.url);

// A small DOM for lib/theme: the root element's dataset and inline custom properties.
const props = new Map();
const root = {
  dataset: {},
  style: {
    setProperty: (name, value) => props.set(name, value),
    removeProperty: (name) => props.delete(name),
  },
};
const store = new Map();
globalThis.localStorage = {
  getItem: (k) => (store.has(k) ? store.get(k) : null),
  setItem: (k, v) => store.set(k, String(v)),
  removeItem: (k) => store.delete(k),
};
globalThis.document = { documentElement: root, addEventListener() {}, visibilityState: 'visible' };
globalThis.window = { addEventListener() {}, matchMedia: () => ({ matches: false, addEventListener() {} }), innerWidth: 800, innerHeight: 600 };
globalThis.MutationObserver = class { observe() {} };
globalThis.getComputedStyle = () => ({ getPropertyValue: () => '', backgroundColor: '' });
globalThis.requestAnimationFrame = (fn) => fn();

const theme = await import(new URL('../lib/theme.ts', import.meta.url));
const { answerPanel, PANEL_METHODS, readZip, toBase64 } = await import(new URL('../app-ui/data/plugins.ts', import.meta.url));

const DUSK = {
  key: 'dusk-theme/dusk',
  label: 'Dusk',
  dark: { canvas: '#0b0e14', panel: '#11151f', text: '#e6e9f2', accent: '#7aa2f7' },
  light: { canvas: '#e9ecf3', panel: '#f7f8fb', text: '#1a2033', accent: '#3456c4' },
};

test('a plugin theme is a preset of Light and Dark, and comes off again', () => {
  root.dataset.theme = 'dark';
  theme.applyLook('dark', { preset: DUSK });
  assert.equal(props.get('--canvas'), '#0b0e14');
  assert.equal(props.get('--text'), '#e6e9f2');
  assert.equal(root.dataset.pluginTheme, 'dusk-theme/dusk');
  assert.equal(theme.readLook('dark').preset.key, 'dusk-theme/dusk');

  theme.applyThemeMode('light');
  assert.equal(props.get('--canvas'), undefined, 'Light has its own preset');
  theme.applyLook('light', { preset: DUSK });
  assert.equal(props.get('--canvas'), '#e9ecf3');

  root.dataset.contrast = 'high';
  theme.paintLook();
  assert.equal(props.get('--canvas'), undefined, 'high contrast keeps Noyce colours');
  delete root.dataset.contrast;

  theme.applyLook('light', { preset: DUSK, accent: '#7a1fa2' });
  assert.equal(props.get('--accent'), '#7a1fa2', 'an accent goes on top of the preset');
  assert.equal(props.get('--canvas'), '#e9ecf3');

  theme.applyLook('light', {});
  assert.equal(props.get('--canvas'), undefined);
  assert.equal(root.dataset.pluginTheme, undefined);
});

test('a plugin theme chosen before Light and Dark were separate stays on both', () => {
  store.delete('noyce-look-light'); store.delete('noyce-look-dark');
  store.set('noyce-plugin-theme', JSON.stringify(DUSK));
  assert.equal(theme.readLook('light').preset.key, DUSK.key);
  assert.equal(theme.readLook('dark').preset.key, DUSK.key);
  store.set('noyce-plugin-theme', JSON.stringify({ key: 'night/only', label: 'Night', dark: DUSK.dark }));
  assert.equal(theme.readLook('light').preset, undefined, 'it has no light colours');
  assert.equal(theme.readLook('dark').preset.key, 'night/only');
  store.delete('noyce-plugin-theme');
});

test('presets follow their plugin: new colours apply, a removed one goes', () => {
  root.dataset.theme = 'dark';
  theme.applyLook('dark', { preset: DUSK, accent: '#ff0000' });
  theme.applyLook('light', { preset: DUSK });
  theme.syncPresets([{ ...DUSK, dark: { ...DUSK.dark, canvas: '#111111' } }]);
  assert.equal(props.get('--canvas'), '#111111');
  assert.equal(theme.readLook('dark').accent, '#ff0000');
  theme.syncPresets([]);
  assert.equal(theme.readLook('dark').preset, undefined);
  assert.equal(theme.readLook('light').preset, undefined);
  assert.equal(props.get('--text'), undefined);
  theme.applyLook('dark', {});
});

test('theme colours cannot carry anything but known tokens with hex values', () => {
  assert.deepEqual(theme.cleanThemeColors({ text: '#ABCDEF', canvas: 'red; } body { display:none', 'x-evil': '#000000', accent: 'url(https://evil)' }), { text: '#abcdef' });
  assert.equal(theme.cleanPluginTheme({ key: '../../x', label: 'X', dark: { text: '#000000' } }), null);
  assert.equal(theme.cleanPluginTheme({ key: 'a-b/c-d', label: 'X', dark: { text: 'blue' } }), null);
  store.set('noyce-look-dark', JSON.stringify({ preset: { key: 'dusk-theme/dusk', label: 'Dusk', dark: { canvas: 'expression(alert(1))' } } }));
  assert.deepEqual(theme.readLook('dark'), {}, 'a tampered stored theme is ignored');
  store.delete('noyce-look-dark');
});

const ctx = {
  chat: () => ({ title: 'Checkout', agent: 'Claude Code', project: 'storefront', state: 'idle' }),
  changes: async () => [{ file: 'a.ts', added: 3, removed: 1, patch: 'secret patch text' }, { file: 'b.ts', added: 2, removed: 0, patch: '' }],
  theme: () => ({ mode: 'dark', colors: { text: '#ffffff' } }),
};

test('the panel bridge answers only approved methods', async () => {
  const all = ['chat.read', 'chat.changes.read', 'theme.read'];
  const chat = await answerPanel({ noyce: 1, id: 1, method: 'chat.get' }, all, ctx);
  assert.deepEqual(chat, { noyce: 1, id: 1, ok: true, result: ctx.chat() });
  const changes = await answerPanel({ noyce: 1, id: 2, method: 'chat.changes' }, all, ctx);
  assert.deepEqual(changes.result, { files: [{ file: 'a.ts', added: 3, removed: 1 }, { file: 'b.ts', added: 2, removed: 0 }], added: 5, removed: 1 });
  assert.ok(!JSON.stringify(changes).includes('secret patch'), 'diff text never reaches the panel');

  const denied = await answerPanel({ noyce: 1, id: 3, method: 'chat.changes' }, ['chat.read'], ctx);
  assert.equal(denied.ok, false);
  assert.match(denied.error, /may not see which files/);
  assert.match(denied.error, /"chat.changes.read"/);
  const none = await answerPanel({ noyce: 1, id: 4, method: 'theme.get' }, [], ctx);
  assert.equal(none.ok, false);

  for (const method of ['settings.write', 'secrets.read', '__proto__', 'constructor', 'toString']) {
    const unknown = await answerPanel({ noyce: 1, id: 5, method }, all, ctx);
    assert.equal(unknown.ok, false, method);
    assert.match(unknown.error, /has no method/);
  }
  assert.deepEqual(Object.values(PANEL_METHODS).sort(), all.sort(), 'every method needs a read-only permission');
});

test('the panel bridge ignores messages that are not calls and refuses large ones', async () => {
  for (const data of [null, 'chat.get', [1], { id: 1, method: 'chat.get' }, { noyce: 2, id: 1, method: 'chat.get' }, { noyce: 1, id: 0, method: 'chat.get' }, { noyce: 1, id: 1.5, method: 'chat.get' }, { noyce: 1, id: '1', method: 'chat.get' }]) {
    assert.equal(await answerPanel(data, ['chat.read'], ctx), null, JSON.stringify(data));
  }
  const big = await answerPanel({ noyce: 1, id: 9, method: 'chat.get', pad: 'x'.repeat(5000) }, ['chat.read'], ctx);
  assert.equal(big.ok, false);
  assert.match(big.error, /too large/);
});

function zip(entries) {
  const locals = [];
  const central = [];
  let offset = 0;
  for (const { name, data, method = 8, flags = 0 } of entries) {
    const nameBytes = Buffer.from(name);
    const body = method === 8 ? deflateRawSync(data) : data;
    const local = Buffer.alloc(30);
    local.writeUInt32LE(0x04034b50, 0); local.writeUInt16LE(flags, 6); local.writeUInt16LE(method, 8);
    local.writeUInt32LE(body.length, 18); local.writeUInt32LE(data.length, 22); local.writeUInt16LE(nameBytes.length, 26);
    const head = Buffer.alloc(46);
    head.writeUInt32LE(0x02014b50, 0); head.writeUInt16LE(flags, 8); head.writeUInt16LE(method, 10);
    head.writeUInt32LE(body.length, 20); head.writeUInt32LE(data.length, 24); head.writeUInt16LE(nameBytes.length, 28); head.writeUInt32LE(offset, 42);
    locals.push(local, nameBytes, body);
    central.push(head, nameBytes);
    offset += 30 + nameBytes.length + body.length;
  }
  const dir = Buffer.concat(central);
  const end = Buffer.alloc(22);
  end.writeUInt32LE(0x06054b50, 0); end.writeUInt16LE(entries.length, 8); end.writeUInt16LE(entries.length, 10);
  end.writeUInt32LE(dir.length, 12); end.writeUInt32LE(offset, 16);
  const all = Buffer.concat([...locals, dir, end]);
  return all.buffer.slice(all.byteOffset, all.byteOffset + all.length);
}

test('plugin zip files unpack stored and deflated files and skip folders and hidden files', async () => {
  const manifest = Buffer.from('{"id":"x"}');
  const files = await readZip(zip([
    { name: 'my-plugin/', data: Buffer.alloc(0), method: 0 },
    { name: 'my-plugin/noyce-plugin.json', data: manifest },
    { name: 'my-plugin/panel/index.html', data: Buffer.from('<p>hi</p>'.repeat(50)), method: 0 },
    { name: '__MACOSX/my-plugin/._x', data: Buffer.from('junk') },
    { name: 'my-plugin/.git/config', data: Buffer.from('junk') },
  ]));
  assert.deepEqual(files.map((f) => f.path), ['my-plugin/noyce-plugin.json', 'my-plugin/panel/index.html']);
  assert.equal(Buffer.from(files[0].data).toString(), '{"id":"x"}');
  assert.equal(Buffer.from(files[1].data).toString().length, 450);
  assert.equal(Buffer.from(toBase64(files[0].data), 'base64').toString(), '{"id":"x"}');
});

test('plugin zip files that are too big, encrypted or damaged are refused before unpacking', async () => {
  await assert.rejects(readZip(zip([{ name: 'big.js', data: Buffer.alloc(1024 * 1024 + 1) }])), /larger than 1 MB/);
  await assert.rejects(readZip(zip([0, 1, 2].map((i) => ({ name: `f${i}.js`, data: Buffer.alloc(900 * 1024) })))), /larger than 2 MB/);
  await assert.rejects(readZip(zip([{ name: 'secret.js', data: Buffer.from('x'), flags: 1 }])), /password protected/);
  await assert.rejects(readZip(new TextEncoder().encode('not a zip').buffer), /not a zip file/);
});
