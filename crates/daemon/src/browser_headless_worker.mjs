import { randomUUID } from 'node:crypto';
import { existsSync } from 'node:fs';
import { writeFile } from 'node:fs/promises';
import { createRequire } from 'node:module';
import path from 'node:path';
import { createInterface } from 'node:readline';

const IDLE_REAP_MS = 300_000;
const MAX_TABS = 9;
const SETTLE_MS = 300;
const NAV_TIMEOUT_MS = 20_000;

const SENSITIVE_FIELD = 'Noyce does not let agents type into payment, bank or verification-code fields. Ask the user to fill in this field themselves, then continue.';
const SENSITIVE_SOURCE = String.raw`function sensitive(el) {
  if (!el) return false;
  const tag = String(el.tagName || '').toLowerCase();
  if (tag === 'iframe' || tag === 'frame' || tag === 'object' || tag === 'embed') return true;
  const auto = String(el.getAttribute?.('autocomplete') || '').toLowerCase();
  if (/(^|\s)(one-time-code|cc-[a-z-]+|transaction-[a-z]+)(\s|$)/.test(auto)) return true;
  const labels = [];
  for (const label of el.labels || []) labels.push(label.textContent || '');
  const words = [el.name, el.id, el.getAttribute?.('aria-label'), el.getAttribute?.('placeholder'), el.getAttribute?.('data-testid'), ...labels]
    .map((part) => String(part || '')).join(' ').toLowerCase();
  return /passcode|card.?(num|no\b|number|holder)|credit.?card|\bcc.?(num|number|cvc|csc|exp)|\bcvv|\bcvc|\bcsc\b|security.?code|expir|\biban\b|sort.?code|routing.?num|account.?num|\bpin\b|\botp\b|one.?time|verification.?code|\b2fa\b|\bmfa\b|\bssn\b|social.?security/.test(words);
}`;

const PRELUDE = `${SENSITIVE_SOURCE}
function find(target) {
  if (!target) return null;
  try {
    return target.ref ? document.querySelector('[data-noyce-ref="' + target.ref + '"]') : document.querySelector(target.selector);
  } catch { return null; }
}
function visible(el) {
  const rect = el.getBoundingClientRect();
  const style = getComputedStyle(el);
  return rect.width > 0 && rect.height > 0 && style.visibility !== 'hidden' && style.display !== 'none';
}
function name(el) {
  const label = el.labels && el.labels[0] ? el.labels[0].textContent : '';
  return String(el.getAttribute('aria-label') || label || el.getAttribute('placeholder') || el.getAttribute('title') || el.getAttribute('alt') || el.innerText || el.value || '').replace(/\\s+/g, ' ').trim().slice(0, 120);
}
function rect(el) {
  const r = el.getBoundingClientRect();
  return { x: r.x, y: r.y, width: r.width, height: r.height };
}`;

function buildPageScript(step, job) {
  const args = JSON.stringify({ target: job.target ?? null, value: job.value ?? '', direction: job.direction ?? '', text: job.text ?? '' });
  const missing = JSON.stringify('Could not find the element. Take a new snapshot and use one of its refs, or check the CSS selector.');
  const body = {
    snapshot: `
      for (const old of document.querySelectorAll('[data-noyce-ref]')) old.removeAttribute('data-noyce-ref');
      const found = document.querySelectorAll('a[href],button,input,select,textarea,summary,[contenteditable=""],[contenteditable="true"],[role=button],[role=link],[role=checkbox],[role=radio],[role=tab],[role=menuitem],[role=option],[role=switch],[role=combobox],[role=textbox],iframe');
      const elements = [];
      let n = 0;
      for (const el of found) {
        if (elements.length >= 300) break;
        if (!visible(el) || el.closest('[aria-hidden="true"]')) continue;
        const ref = 'e' + (++n);
        el.setAttribute('data-noyce-ref', ref);
        const item = { ref, tag: el.tagName.toLowerCase(), name: name(el) };
        const role = el.getAttribute('role'); if (role) item.role = role;
        if (el.type && el.tagName !== 'BUTTON') item.type = String(el.type);
        if (sensitive(el)) item.sensitive = true;
        if (String(el.type).toLowerCase() === 'password') item.secret = true;
        if (!item.sensitive && !item.secret && 'value' in el && el.tagName !== 'BUTTON' && el.value) item.value = String(el.value).slice(0, 200);
        if (el.disabled) item.disabled = true;
        if (el.checked) item.checked = true;
        if (el.tagName === 'A') item.href = String(el.href).slice(0, 300);
        if (el.tagName === 'SELECT') item.options = [...el.options].slice(0, 30).map((o) => o.label || o.value);
        elements.push(item);
      }
      return { title: document.title.slice(0, 300), elements, truncated: found.length > elements.length && elements.length >= 300 };`,
    locate: `
      const el = find(a.target);
      if (!el) return { error: ${missing} };
      el.scrollIntoView({ block: 'center', inline: 'center' });
      const r = rect(el);
      const x = r.x + r.width / 2, y = r.y + r.height / 2;
      const top = document.elementFromPoint(x, y);
      const result = { x, y, rect: r, viewport: { width: innerWidth, height: innerHeight }, element: { tag: el.tagName.toLowerCase(), name: name(el) } };
      if (el.disabled) result.disabled = true;
      if (top && top !== el && !el.contains(top)) result.covered_by = top.tagName.toLowerCase();
      return result;`,
    focus: `
      const el = find(a.target);
      if (!el) return { error: ${missing} };
      if (sensitive(el)) return { error: ${JSON.stringify(SENSITIVE_FIELD)}, sensitive: true };
      const editable = el.isContentEditable || el.tagName === 'TEXTAREA' || (el.tagName === 'INPUT' && !/^(button|submit|reset|checkbox|radio|file|image|range|color|hidden)$/i.test(el.type));
      if (!editable) return { error: 'Could not type because the element is not a text field. Take a snapshot and pick an input, text area or editable element.' };
      if (el.disabled || el.readOnly) return { error: 'Could not type because the field is disabled or read-only.' };
      el.scrollIntoView({ block: 'center' });
      el.focus();
      if (document.activeElement !== el) return { error: 'Could not type because the field did not take focus. Click it first, then type.' };
      if (el.isContentEditable) { const range = document.createRange(); range.selectNodeContents(el); const s = getSelection(); s.removeAllRanges(); s.addRange(range); }
      else el.select();
      return { element: { tag: el.tagName.toLowerCase(), name: name(el) }, secret: String(el.type).toLowerCase() === 'password' };`,
    active: `
      const el = document.activeElement;
      return { sensitive: sensitive(el) };`,
    select: `
      const el = find(a.target);
      if (!el) return { error: ${missing} };
      if (el.tagName !== 'SELECT') return { error: 'Could not select because the element is not a drop-down list. Use click for custom menus.' };
      if (sensitive(el)) return { error: ${JSON.stringify(SENSITIVE_FIELD)}, sensitive: true };
      const option = [...el.options].find((o) => o.value === a.value) || [...el.options].find((o) => o.label.trim() === a.value.trim());
      if (!option) return { error: 'Could not select because no option has that value or label. Take a snapshot to see the options.' };
      el.value = option.value;
      el.dispatchEvent(new Event('input', { bubbles: true }));
      el.dispatchEvent(new Event('change', { bubbles: true }));
      return { element: { tag: 'select', name: name(el) }, selected: option.label || option.value };`,
    scroll: `
      if (a.target) {
        const el = find(a.target);
        if (!el) return { error: ${missing} };
        el.scrollIntoView({ block: 'center' });
      } else if (a.direction === 'top') scrollTo(0, 0);
      else if (a.direction === 'bottom') scrollTo(0, document.documentElement.scrollHeight);
      else scrollBy(0, (a.direction === 'up' ? -0.8 : 0.8) * innerHeight);
      return { scroll_y: Math.round(scrollY), page_height: document.documentElement.scrollHeight, viewport_height: innerHeight };`,
    present: `
      if (a.target) { const el = find(a.target); return { found: !!el && visible(el) }; }
      return { found: (document.body ? document.body.innerText : '').includes(a.text) };`,
  };
  return `(() => { ${PRELUDE}\nconst a = ${args};\ntry {${body[step]}\n} catch (e) { return { error: 'The page did not respond to the agent action. Wait for it to load and retry.' }; } })()`;
}

function isAllowedBrowserNavigation(input) {
  if (typeof input !== 'string' || input.length > 2048 || !/^https?:\/\//i.test(input)) return false;
  try {
    const url = new URL(input);
    return (url.protocol === 'https:' || url.protocol === 'http:') && !url.username && !url.password && url.hostname !== '';
  } catch {
    return false;
  }
}

function loggableRequestUrl(raw) {
  try {
    const url = new URL(raw);
    return `${url.protocol}//${url.host}${url.pathname}`;
  } catch {
    return String(raw || '').split(/[?#]/)[0];
  }
}

class PageLog {
  constructor() {
    this.entries = [];
  }
  add(kind, message, source) {
    this.entries.push({
      kind,
      message: String(message ?? '').slice(0, 1000),
      ...(source ? { source: String(source).slice(0, 300) } : {}),
      time: new Date().toISOString(),
    });
    if (this.entries.length > 50) this.entries.shift();
  }
  list() {
    return [...this.entries];
  }
}

function captureRect(rect, viewport) {
  if (!rect || !viewport) return null;
  const x = Math.max(0, Math.round(rect.x));
  const y = Math.max(0, Math.round(rect.y));
  const right = Math.min(viewport.width, Math.round(rect.x + rect.width));
  const bottom = Math.min(viewport.height, Math.round(rect.y + rect.height));
  const width = Math.max(0, right - x);
  const height = Math.max(0, bottom - y);
  return width >= 2 && height >= 2 ? { x, y, width, height } : null;
}

const KEY_MAP = {
  Enter: 'Enter',
  Tab: 'Tab',
  Escape: 'Escape',
  Backspace: 'Backspace',
  Delete: 'Delete',
  ArrowUp: 'ArrowUp',
  ArrowDown: 'ArrowDown',
  ArrowLeft: 'ArrowLeft',
  ArrowRight: 'ArrowRight',
  Home: 'Home',
  End: 'End',
  PageUp: 'PageUp',
  PageDown: 'PageDown',
  Space: ' ',
  'Shift+Tab': 'Shift+Tab',
};

const settle = () => new Promise((resolve) => setTimeout(resolve, SETTLE_MS));

let cachedPlaywright = null;
function loadPlaywright() {
  if (cachedPlaywright) return cachedPlaywright;
  const localReq = createRequire(import.meta.url);
  const explicit = process.env.NOYCE_PLAYWRIGHT_MODULE?.trim();
  if (explicit) {
    const mod = localReq(explicit);
    if (typeof mod?.chromium?.launchPersistentContext === 'function') {
      cachedPlaywright = mod;
      return mod;
    }
  }
  const nodeModulesRoots = [];
  if (process.env.NODE_PATH) {
    for (const part of process.env.NODE_PATH.split(path.delimiter)) {
      if (part) nodeModulesRoots.push(part);
    }
  }
  const cwd = process.cwd();
  nodeModulesRoots.push(path.join(cwd, 'node_modules'));
  nodeModulesRoots.push(path.join(cwd, 'web', 'node_modules'));
  if (process.env.NOYCE_HOME) {
    nodeModulesRoots.push(path.join(process.env.NOYCE_HOME, 'playwright', 'node_modules'));
  }
  if (process.env.APPDATA) {
    nodeModulesRoots.push(path.join(process.env.APPDATA, 'npm', 'node_modules'));
  }
  nodeModulesRoots.push(path.join(path.dirname(process.execPath), '..', 'lib', 'node_modules'));

  const names = ['playwright', 'playwright-core', '@playwright/test'];
  for (const name of names) {
    try {
      const mod = localReq(name);
      if (typeof mod?.chromium?.launchPersistentContext === 'function') {
        cachedPlaywright = mod;
        return mod;
      }
    } catch { /* try explicit roots */ }
    for (const root of nodeModulesRoots) {
      const pkgDir = path.join(root, ...name.split('/'));
      if (!existsSync(pkgDir)) continue;
      try {
        const req = createRequire(path.join(pkgDir, 'package.json'));
        const mod = req(pkgDir);
        if (typeof mod?.chromium?.launchPersistentContext === 'function') {
          cachedPlaywright = mod;
          return mod;
        }
      } catch { /* keep trying */ }
    }
  }
  throw new Error('Headless browser could not start because Playwright Chromium is not installed. Run "npx playwright install chromium" or open the chat in Noyce Desktop.');
}

const contexts = new Map();
const sessions = new Map();

function sessionKey(profileId, sessionId) {
  return `${profileId}\0${sessionId}`;
}

function dropSessionTabsForProfile(profileId) {
  const prefix = `${profileId}\0`;
  for (const key of sessions.keys()) {
    if (key.startsWith(prefix)) sessions.delete(key);
  }
}

async function closeProfileContext(profileId) {
  dropSessionTabsForProfile(profileId);
  const entry = contexts.get(profileId);
  contexts.delete(profileId);
  if (entry) {
    await entry.context.close().catch(() => undefined);
  }
}

async function getProfileContext(profileId, userDataDir) {
  const existing = contexts.get(profileId);
  if (existing) {
    try {
      // Touch pages() to detect closed browser handles early.
      existing.context.pages();
      existing.lastUsed = Date.now();
      return existing.context;
    } catch {
      contexts.delete(profileId);
      dropSessionTabsForProfile(profileId);
    }
  }
  const { chromium } = loadPlaywright();
  const baseOpts = { headless: true, viewport: { width: 1280, height: 800 } };
  let context = null;
  let lastError = null;
  for (const extra of [{}, { channel: 'chrome' }, { channel: 'msedge' }]) {
    try {
      context = await chromium.launchPersistentContext(userDataDir, { ...baseOpts, ...extra });
      break;
    } catch (err) {
      lastError = err;
    }
  }
  if (!context) {
    const detail = lastError?.message ? ` (${String(lastError.message).split('\n')[0]})` : '';
    throw new Error(`Headless browser could not start because Chromium is unavailable${detail}. Run "npx playwright install chromium" or open the chat in Noyce Desktop.`);
  }
  await context.route('**/*', async (route) => {
    const req = route.request();
    const url = req.url();
    if (req.isNavigationRequest() && url !== 'about:blank' && !isAllowedBrowserNavigation(url)) {
      await route.abort('blockedbyclient');
      return;
    }
    await route.continue();
  });
  context.on('close', () => {
    contexts.delete(profileId);
    dropSessionTabsForProfile(profileId);
  });
  contexts.set(profileId, { context, lastUsed: Date.now() });
  return context;
}

function getSessionState(profileId, sessionId) {
  const key = sessionKey(profileId, sessionId);
  let state = sessions.get(key);
  if (!state) {
    state = { tabs: [], active: '' };
    sessions.set(key, state);
  }
  state.tabs = state.tabs.filter((t) => !t.page.isClosed());
  if (state.active && !state.tabs.some((t) => t.id === state.active)) {
    state.active = state.tabs[state.tabs.length - 1]?.id ?? '';
  }
  return state;
}

function attachPageLog(page) {
  const log = new PageLog();
  page.on('console', (msg) => {
    if (msg.type() !== 'error') return;
    log.add('console', msg.text(), loggableRequestUrl(msg.location()?.url || ''));
  });
  page.on('pageerror', (err) => {
    log.add('console', String(err?.message || err), loggableRequestUrl(page.url()));
  });
  page.on('requestfailed', (req) => {
    const kind = req.resourceType();
    const errText = req.failure()?.errorText || 'Request failed';
    if ((kind !== 'xhr' && kind !== 'fetch' && kind !== 'document') || errText === 'net::ERR_ABORTED') return;
    log.add('network', `${req.method() || 'GET'} ${errText}`, loggableRequestUrl(req.url()));
  });
  page.on('response', (res) => {
    const req = res.request();
    const kind = req.resourceType();
    if ((kind !== 'xhr' && kind !== 'fetch' && kind !== 'document') || res.status() < 400) return;
    log.add('network', `${req.method() || 'GET'} HTTP ${res.status()}`, loggableRequestUrl(res.url()));
  });
  return log;
}

async function evalStep(page, step, job) {
  const res = await page.evaluate(buildPageScript(step, job));
  if (!res || typeof res !== 'object') {
    throw new Error('The page did not respond to the agent action. Wait for it to load and retry.');
  }
  if (typeof res.error === 'string') {
    throw new Error(res.error);
  }
  return res;
}

async function handleRequest(req) {
  const { profile_id, user_data_dir, proof_dir, session_id, job } = req;
  const action = job?.action;
  const state = getSessionState(profile_id, session_id);

  if (action === 'list') {
    return {
      tabs: state.tabs.map((t) => ({
        id: t.id,
        url: isAllowedBrowserNavigation(t.page.url()) ? t.page.url() : t.url,
      })),
      active: state.active,
    };
  }

  const context = await getProfileContext(profile_id, user_data_dir);

  if (action === 'open') {
    if (!isAllowedBrowserNavigation(job.url) || state.tabs.length >= MAX_TABS) {
      throw new Error('Could not open the agent tab because the tab limit was reached or the URL is invalid. Close a tab and request an HTTP or HTTPS address.');
    }
    const existingBlanks = context.pages().filter((p) => p.url() === 'about:blank');
    const page = await context.newPage();
    for (const blank of existingBlanks) {
      if (!state.tabs.some((t) => t.page === blank)) {
        await blank.close().catch(() => undefined);
      }
    }
    const log = attachPageLog(page);
    try {
      await page.goto(job.url, { waitUntil: 'domcontentloaded', timeout: NAV_TIMEOUT_MS });
    } catch (cause) {
      await page.close().catch(() => undefined);
      throw new Error(`Could not open the agent tab because the page did not load (${cause?.message || 'navigation failed'}).`);
    }
    const loadedUrl = page.url();
    if (!isAllowedBrowserNavigation(loadedUrl)) {
      await page.close().catch(() => undefined);
      throw new Error('The page tried to open an unsupported address. Enter an HTTP or HTTPS address without credentials.');
    }
    const tabId = randomUUID();
    state.tabs.push({ id: tabId, url: loadedUrl, page, log });
    state.active = tabId;
    return { tab_id: tabId, url: loadedUrl };
  }

  const tab = state.tabs.find((t) => t.id === job.tab_id);
  if (!tab) {
    throw new Error('Could not run the agent action because the tab is closed. List the available tabs and request the action again.');
  }
  const { page, log } = tab;
  if (page.isClosed() || !isAllowedBrowserNavigation(page.url())) {
    throw new Error('Could not run the agent action because the tab has no loaded page. Open an address first.');
  }
  state.active = tab.id;
  tab.url = page.url();

  switch (action) {
    case 'text': {
      const text = await page.evaluate(() => String(document.body?.innerText || '').slice(0, 50_000));
      return { tab_id: tab.id, text, untrusted: true, url: page.url() };
    }
    case 'snapshot':
      return { tab_id: tab.id, url: page.url(), ...(await evalStep(page, 'snapshot', job)) };
    case 'console':
      return { tab_id: tab.id, url: page.url(), messages: log.list() };
    case 'click': {
      const spot = await evalStep(page, 'locate', job);
      if (spot.disabled) throw new Error('Could not click because the element is disabled.');
      await page.mouse.click(Math.round(Number(spot.x)), Math.round(Number(spot.y)));
      await settle();
      return {
        tab_id: tab.id,
        clicked: spot.element,
        ...(spot.covered_by ? { covered_by: spot.covered_by } : {}),
        url: page.url(),
      };
    }
    case 'type': {
      const field = await evalStep(page, 'focus', job);
      if ((await evalStep(page, 'active', job)).sensitive) throw new Error(SENSITIVE_FIELD);
      await page.keyboard.insertText(job.text ?? '');
      if (job.submit) await page.keyboard.press('Enter');
      await settle();
      return {
        tab_id: tab.id,
        typed_characters: String(job.text ?? '').length,
        into: field.element,
        ...(field.secret ? { secret: true } : {}),
        submitted: job.submit === true,
        url: page.url(),
      };
    }
    case 'press': {
      const mapped = KEY_MAP[job.key ?? ''];
      if (!mapped) throw new Error('Could not press the key because it is not supported.');
      await page.keyboard.press(mapped);
      await settle();
      return { tab_id: tab.id, pressed: job.key, url: page.url() };
    }
    case 'select':
      return { tab_id: tab.id, ...(await evalStep(page, 'select', job)), url: page.url() };
    case 'scroll':
      return { tab_id: tab.id, ...(await evalStep(page, 'scroll', job)), url: page.url() };
    case 'wait': {
      const until = Date.now() + Math.min(15_000, Math.max(100, Number(job.timeout_ms ?? 5000)));
      while (true) {
        const check = await evalStep(page, 'present', job).catch(() => ({ found: false }));
        if (check.found) return { tab_id: tab.id, found: true, url: page.url() };
        if (Date.now() > until) return { tab_id: tab.id, found: false, url: page.url() };
        await new Promise((resolve) => setTimeout(resolve, 200));
      }
    }
    case 'screenshot': {
      let png;
      if (job.target) {
        const spot = await evalStep(page, 'locate', job);
        const clip = captureRect(spot.rect, spot.viewport);
        if (!clip) throw new Error('Could not capture the element because it has no visible area.');
        await settle();
        png = await page.screenshot({ type: 'png', clip });
      } else if (job.full_page) {
        png = await page.screenshot({ type: 'png', fullPage: true });
      } else {
        png = await page.screenshot({ type: 'png' });
      }
      const outPath = path.join(proof_dir, `browser-${Date.now()}-${randomUUID().slice(0, 8)}.png`);
      await writeFile(outPath, png, { mode: 0o600 });
      return { tab_id: tab.id, path: outPath, url: page.url() };
    }
    case 'layout': {
      const size = page.viewportSize() ?? { width: 1280, height: 800 };
      // A headless browser has no pane: the page size is the whole visible area.
      return { tab_id: tab.id, pane: null, viewport: size, emulated: size.width !== 1280 || size.height !== 800, url: page.url() };
    }
    case 'viewport': {
      const size = job.reset ? { width: 1280, height: 800 } : { width: Number(job.width), height: Number(job.height) };
      await page.setViewportSize(size);
      const seen = await page.evaluate(() => ({ width: innerWidth, height: innerHeight }));
      return { tab_id: tab.id, pane: null, viewport: seen, emulated: !job.reset, url: page.url() };
    }
    default:
      throw new Error('Could not run the agent action because it is unknown.');
  }
}

const reaper = setInterval(() => {
  const cutoff = Date.now() - IDLE_REAP_MS;
  for (const [profileId, entry] of contexts.entries()) {
    if (entry.lastUsed < cutoff) {
      void closeProfileContext(profileId);
    }
  }
}, 60_000);
reaper.unref?.();

let shuttingDown = false;
async function shutdown() {
  if (shuttingDown) return;
  shuttingDown = true;
  clearInterval(reaper);
  const timer = setTimeout(() => process.exit(0), 2000);
  timer.unref?.();
  await Promise.allSettled([...contexts.keys()].map((id) => closeProfileContext(id)));
  process.exit(0);
}

process.on('SIGINT', () => { void shutdown(); });
process.on('SIGTERM', () => { void shutdown(); });

const rl = createInterface({ input: process.stdin, crlfDelay: Infinity });
rl.on('close', () => { void shutdown(); });

for await (const line of rl) {
  const trimmed = line.trim();
  if (!trimmed) continue;
  let req;
  try {
    req = JSON.parse(trimmed);
  } catch {
    continue;
  }
  const id = req?.id ?? '';
  try {
    const result = await handleRequest(req);
    process.stdout.write(`${JSON.stringify({ id, ok: true, result })}\n`);
  } catch (err) {
    process.stdout.write(`${JSON.stringify({ id, ok: false, error: String(err?.message || err || 'Headless browser action failed.') })}\n`);
  }
}
