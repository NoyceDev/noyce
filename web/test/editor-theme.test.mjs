import assert from 'node:assert/strict';
import test from 'node:test';

function fakeDocument(theme, contrast, osLight) {
  globalThis.document = { documentElement: { dataset: { ...(theme ? { theme } : {}), ...(contrast ? { contrast } : {}) } } };
  globalThis.window = { matchMedia: (q) => ({ matches: q.includes('light') ? osLight : !osLight }) };
}

test('the editor theme follows Appearance, the computer under System, and high contrast', async () => {
  const { monacoTheme, effectiveLight } = await import('../lib/theme.ts');
  fakeDocument(undefined, undefined, true);
  assert.equal(effectiveLight(), true, 'System on a light OS is light (it used to be dark)');
  assert.equal(monacoTheme(), 'vs');
  fakeDocument(undefined, undefined, false);
  assert.equal(monacoTheme(), 'noyce-black');
  fakeDocument('light', undefined, false);
  assert.equal(monacoTheme(), 'vs');
  fakeDocument('dark', 'high', true);
  assert.equal(monacoTheme(), 'hc-black');
  fakeDocument('light', 'high', false);
  assert.equal(monacoTheme(), 'hc-light');
});
