import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test, { beforeEach } from 'node:test';
import vm from 'node:vm';
import { spawnSync } from 'node:child_process';

// A small DOM for lib/theme: the root element's dataset and inline custom properties.
const props = new Map();
const root = { dataset: {}, style: { setProperty: (k, v) => props.set(k, v), removeProperty: (k) => props.delete(k) } };
const store = new Map();
let osLight = false;
globalThis.localStorage = { getItem: (k) => store.get(k) ?? null, setItem: (k, v) => store.set(k, String(v)), removeItem: (k) => store.delete(k) };
globalThis.document = { documentElement: root, addEventListener() {}, visibilityState: 'visible' };
globalThis.window = { addEventListener() {}, matchMedia: (q) => ({ matches: q.includes('light') ? osLight : !osLight, addEventListener() {} }) };
globalThis.MutationObserver = class { observe() {} };
globalThis.requestAnimationFrame = () => {};

const theme = await import('../lib/theme.ts');
const read = (path) => readFileSync(new URL(path, import.meta.url), 'utf8');
const css = read('../app-ui/app.css');
const BLACK = { canvas: '#000000', panel: '#050505', raised: '#0d0d0d', hover: '#151515', selected: '#1c220b', line: '#1c1c1c', 'line-strong': '#2c2c2c', 'code-bg': '#111111', 'on-accent': '#0a0d02', 'on-attention': '#050505', 'warn-bg': '#17130a' };
const rgb = (hex) => [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16));
const contrast = (a, b) => theme.contrastRatio(rgb(a), rgb(b));
const block = (selector) => {
  const body = css.slice(css.indexOf(`\n${selector} {`)).match(/\{([^}]*)\}/)[1];
  return Object.fromEntries([...body.matchAll(/--([a-z0-9-]+):\s*(#[0-9a-f]{6})/gi)].map(([, k, v]) => [k, v.toLowerCase()]));
};

beforeEach(() => { props.clear(); store.clear(); root.dataset = {}; osLight = false; });

test('the dark theme is true black, in the app and in the colours the settings start from', () => {
  const dark = block(':root'), light = block(":root[data-theme='light']");
  for (const [token, value] of Object.entries(BLACK)) assert.equal(dark[token], value, `--${token}`);
  assert.equal(dark.text, '#f5eee5');
  assert.equal(dark.accent, '#c9f24b');
  for (const [side, colors] of [['dark', dark], ['light', light]])
    for (const [token, value] of Object.entries(theme.NOYCE_COLORS[side])) assert.equal(value, colors[token], `${side} --${token}`);
});

test('with nothing saved the app opens in Dark, whatever the computer uses', () => {
  osLight = true;
  assert.equal(theme.readThemeMode(), 'dark');
  theme.showThemeMode();
  assert.equal(root.dataset.theme, 'dark');
  assert.equal(store.size, 0, 'showing the default is not a choice');
});

test('System is saved as a choice of its own; a saved Light or Dark stays', () => {
  for (const mode of ['light', 'dark', 'system']) {
    theme.applyThemeMode(mode);
    assert.equal(store.get('noyce-theme'), mode);
    assert.equal(theme.readThemeMode(), mode);
    assert.equal(root.dataset.theme, mode === 'system' ? undefined : mode);
  }
});

test('the page has its colours before anything is drawn', () => {
  const script = read('../../crates/daemon/src/theme-init.js');
  const start = (saved) => {
    const dataset = {}, style = {};
    vm.runInNewContext(script, {
      localStorage: { getItem: (k) => saved[k] ?? null },
      document: { documentElement: { dataset, style: { setProperty: (k, v) => { style[k] = v; } } } },
      matchMedia: () => ({ matches: true }),
    });
    return { theme: dataset.theme, contrast: dataset.contrast, style };
  };
  assert.deepEqual(start({}), { theme: 'dark', contrast: undefined, style: {} });
  assert.equal(start({ 'noyce-theme': 'light' }).theme, 'light');
  assert.equal(start({ 'noyce-theme': 'system' }).theme, undefined);
  assert.equal(start({ 'noyce-contrast': 'high' }).contrast, 'high');
  assert.deepEqual(start({ 'noyce-ground-dark': '#101010', 'noyce-ground-light': '#ffffff' }).style, { '--canvas': '#101010' });
  assert.deepEqual(start({ 'noyce-theme': 'system', 'noyce-ground-light': '#fafafa' }).style, { '--canvas': '#fafafa' });
  assert.deepEqual(start({ 'noyce-ground-dark': 'url(x)' }).style, {});
});

test('the old blue-black is gone everywhere it was a background', () => {
  const found = spawnSync('git', ['grep', '-InoiE', '040D11|0B1C22|0F2127|13262C|15282E|26393F|0D1015|07171D', '--', '.', ':!web/public/downloads', ':!web/test', ':!web/components/jake', ':!crates/daemon/src/app-ui.js'], { cwd: new URL('../../', import.meta.url), encoding: 'utf8' });
  assert.equal(found.stdout.trim(), '');
});

test('any accent keeps the dark theme black, with panels that step up in order', () => {
  for (const accent of ['#ff0000', '#103c46', '#ffffff', '#facc15', '#2563eb']) {
    const c = { ...theme.NOYCE_COLORS.dark, ...theme.lookColors({ accent }, 'dark') };
    assert.equal(c.canvas, '#000000');
    const light = (hex) => rgb(hex).reduce((n, v) => n + v, 0);
    for (const [token, most] of [['panel', 14], ['raised', 24], ['hover', 36], ['code-bg', 30]]) assert.ok(Math.max(...rgb(c[token])) <= most, `${accent} ${token} ${c[token]}`);
    assert.ok(light(c.panel) < light(c.raised) && light(c.raised) < light(c.hover) && light(c.hover) < light(c['line-strong']), accent);
    for (const text of ['accent', 'text', 'muted', 'faint']) for (const on of ['canvas', 'panel', 'raised', 'selected']) {
      if (text === 'accent' && on === 'selected') continue;
      assert.ok(contrast(c[text], c[on]) >= 4.5, `${accent}: ${text} on ${on} is ${contrast(c[text], c[on]).toFixed(2)}`);
    }
    assert.ok(contrast(c['on-accent'], c.accent) >= 4.5, `${accent}: text on the accent`);
  }
});

// Every colour of the default look that is lime or moss, on the element that wears it (#984).
test('an accent takes over every lime and moss colour, and each still reads', () => {
  for (const side of ['dark', 'light']) for (const high of [false, true]) for (const accent of ['#8b5cf6', '#ff0000', '#103c46', '#ffffff', '#000000', '#facc15']) {
    const at = `${side}${high ? ' high contrast' : ''} ${accent}`;
    const own = { ...theme.NOYCE_COLORS[side], ...(high ? { panel: side === 'dark' ? '#000000' : '#ffffff', 'code-bg': side === 'dark' ? '#161616' : '#f0f0f0' } : {}) };
    const colors = theme.lookColors({ accent }, side, high);
    const c = { ...own, ...colors };
    assert.equal(colors.live, c.accent, `${at}: working dots`);
    assert.equal(colors['brand-mark'], c.accent, `${at}: the mark`);
    const knob = side === 'dark' ? '#f5eee5' : '#ffffff';
    assert.ok(contrast(colors.secondary, knob) >= 3, `${at}: the knob on a switch is ${contrast(colors.secondary, knob).toFixed(2)}`);
    assert.ok(contrast(colors.secondary, c.panel) >= 3, `${at}: a switch on the panel is ${contrast(colors.secondary, c.panel).toFixed(2)}`);
    assert.ok(contrast(colors.code, c['code-bg']) >= (high ? 7 : 4.5), `${at}: code is ${contrast(colors.code, c['code-bg']).toFixed(2)}`);
  }
});

test('a preset with an accent takes the lime away too, and keeps the colours it names', () => {
  const preset = { key: 'dusk/dusk', label: 'Dusk', dark: { accent: '#7aa2f7', code: '#f7b37a' } };
  const c = theme.lookColors({ preset }, 'dark');
  assert.equal(c.live, '#7aa2f7');
  assert.equal(c['brand-mark'], '#7aa2f7');
  assert.equal(c.code, '#f7b37a');
  assert.ok(c.secondary && c.selected, 'switches and selected rows');
  const own = theme.lookColors({ preset, accent: '#ff5555' }, 'dark');
  assert.equal(own.live, own.accent, 'an accent of the person wins over the preset');
  assert.deepEqual(theme.lookColors({ preset: { ...preset, dark: { canvas: '#0b0e14' } } }, 'dark'), { canvas: '#0b0e14' }, 'no accent, no change');
});

test('Send and the search marks follow the accent, and a reset brings the lime back', () => {
  for (const selector of [':root', ":root[data-theme='light']"]) assert.doesNotMatch(css.slice(css.indexOf(`\n${selector} {`)).match(/\{([^}]*)\}/)[1], /--(on-)?action: #/);
  assert.match(css, /--action: var\(--accent\);\s*--on-action: var\(--on-accent\);/);
  root.dataset.theme = 'dark';
  theme.applyLook('dark', { accent: '#8b5cf6' });
  assert.ok(props.get('--live') && props.get('--secondary'));
  theme.applyLook('dark', {});
  assert.deepEqual([...props.keys()], []);
});

test('an accent in Light keeps its surfaces, and reads on the background too', () => {
  assert.deepEqual(theme.lookColors({ accent: '#2563eb' }, 'light'), { accent: '#235ddd', canvas: '#e6e8ea', panel: '#f7f8fa', raised: '#fcfdff', hover: '#e8eaee', 'code-bg': '#e7e9ed', line: '#d3d7dd', 'line-strong': '#c0c5cd', 'on-accent': '#ffffff', 'accent-tint': '#e2e9f7', selected: '#e2e9f7', live: '#235ddd', 'brand-mark': '#235ddd', secondary: '#235ddd', code: '#235ddd' });
});

test('any background and foreground stay readable, on every surface', () => {
  for (const side of ['dark', 'light']) for (const background of ['#000000', '#ffffff', '#070708', '#faf4e5', '#808080', '#2a1040']) for (const foreground of [undefined, '#ffffff', '#435155', '#ff0000', '#000000']) {
    const c = { ...theme.NOYCE_COLORS[side], ...theme.lookColors({ background, foreground, accent: '#cb4b16' }, side) };
    for (const text of ['text', 'text-2', 'muted', 'faint']) for (const on of ['canvas', 'panel', 'raised', 'hover', 'selected'])
      assert.ok(contrast(c[text], c[on]) >= 4.5, `${side} ${background} ${foreground}: ${text} ${c[text]} on ${on} ${c[on]} is ${contrast(c[text], c[on]).toFixed(2)}`);
    assert.ok(contrast(c.accent, c.panel) >= 4.5);
    for (const [state, value] of [['danger', side === 'dark' ? '#ff7a8f' : '#b0123a'], ['ok', side === 'dark' ? '#bcd1c1' : '#2f6b4a']]) assert.ok(contrast(value, c.panel) >= 4.5, `${side} ${background}: ${state}`);
  }
});

test('a black background of its own is the same black theme', () => {
  const { NOYCE_COLORS, lookColors } = theme;
  const c = { ...NOYCE_COLORS.dark, ...lookColors({ background: '#000000' }, 'dark') };
  for (const token of ['canvas', 'panel', 'raised', 'hover', 'selected', 'line', 'line-strong', 'code-bg']) assert.equal(c[token], BLACK[token], token);
});

test('Light and Dark keep their own colours; what was saved before is kept for both', () => {
  store.set('noyce-accent', '#38bdf8');
  assert.deepEqual(theme.readLook('dark'), { accent: '#38bdf8' });
  assert.deepEqual(theme.readLook('light'), { accent: '#38bdf8' });
  root.dataset.theme = 'dark';
  theme.applyLook('dark', { background: '#101010' });
  assert.equal(props.get('--canvas'), '#101010');
  assert.equal(store.get('noyce-ground-dark'), '#101010', 'the next start opens on it');
  assert.deepEqual(theme.readLook('light'), { accent: '#38bdf8' }, 'the other theme keeps the accent');
  theme.applyThemeMode('light');
  assert.notEqual(props.get('--canvas'), '#101010');
  theme.applyLook('dark', {});
  assert.deepEqual(theme.readLook('dark'), {}, 'reset is a choice: the old accent does not come back');
});

test('high contrast keeps its own black and white and takes only the accent', () => {
  root.dataset.theme = 'dark';
  root.dataset.contrast = 'high';
  theme.applyLook('dark', { background: '#101010', foreground: '#ff0000', accent: '#103c46' });
  assert.equal(props.get('--canvas'), undefined);
  assert.equal(props.get('--text'), undefined);
  assert.ok(contrast(props.get('--accent'), '#000000') >= 7);
});

test('a saved look cannot carry anything but colours', () => {
  store.set('noyce-look-dark', JSON.stringify({ background: 'url(https://evil)', accent: '#ABCDEF', foreground: 7, preset: { key: '../x' }, extra: 1 }));
  assert.deepEqual(theme.readLook('dark'), { accent: '#abcdef' });
  store.set('noyce-look-dark', 'nonsense');
  assert.deepEqual(theme.readLook('dark'), {});
});

test('the text size is one of four and starts at the normal one', () => {
  assert.equal(theme.readTextSize(), '1');
  theme.applyTextSize('1.1');
  assert.equal(props.get('--text-scale'), '1.1');
  assert.equal(theme.readTextSize(), '1.1');
  store.set('noyce-text-size', '40');
  assert.equal(theme.readTextSize(), '1');
  theme.applyTextSize('1');
  assert.equal(props.get('--text-scale'), undefined);
});
