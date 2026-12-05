import assert from 'node:assert/strict';
import test from 'node:test';
import { linkRoute } from '../app-ui/ui/open-link.mjs';

const pane = { pane: true };

test('web pages, pdf and html links open in the Noyce browser when a pane can host them', () => {
  for (const url of ['https://example.com/', 'https://example.com/spec.pdf', 'http://localhost:3000/index.html', 'https://github.com/NoyceDev/noyce/pull/12', 'https://noyce.dev/docs/account-profiles']) {
    assert.equal(linkRoute(url, pane), 'pane', url);
  }
});

test('without a pane every web link keeps opening externally', () => {
  assert.equal(linkRoute('https://example.com/a.pdf'), 'external');
  assert.equal(linkRoute('https://example.com/', { pane: false }), 'external');
});

test('Ctrl or Cmd click asks for the system browser', () => {
  assert.equal(linkRoute('https://example.com/', { pane: true, external: true }), 'external');
});

test('mail, sign-in, account and download links leave the app', () => {
  assert.equal(linkRoute('mailto:hi@noyce.dev', pane), 'external');
  for (const url of ['https://noyce.dev/account', 'https://noyce.dev/sign-in?next=/', 'https://relay.noyce.dev/pair/abc', 'https://github.com/login/device', 'https://github.com/login/oauth/authorize?x=1',
    'https://example.com/Noyce-Setup.exe', 'https://example.com/app.dmg', 'https://example.com/app.apk']) {
    assert.equal(linkRoute(url, pane), 'external', url);
  }
});

test('unsafe or non-web addresses are ignored or kept out of the pane', () => {
  for (const url of ['javascript:alert(1)', 'file:///etc/passwd', 'not a url', '', 'data:text/html,hi']) assert.equal(linkRoute(url, pane), 'ignore', url);
  assert.equal(linkRoute('https://user:pw@example.com/', pane), 'external');
});
