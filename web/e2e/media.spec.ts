import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { chmod, mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import type { Page } from '@playwright/test';
import { type Daemon, startDaemon } from './daemon';
import { AxeBuilder, setTheme, test as base, expect } from './fixtures';

// A screen recording with a real daemon and the real ffmpeg: attached, read, sent with sheets of
// its frames and a transcript for the agent, and shown. The files are made here. A small stand-in
// that speaks whisper.cpp's command line writes the transcript of the recording without subtitles.

const NO_FFMPEG = spawnSync('ffmpeg', ['-version']).status !== 0;
const REASON = 'ffmpeg is not installed here; CI installs it on Linux';

interface Setup { daemon: Daemon; folder: string }
// Chats whose folder is in the temp folder are hidden.
async function scratch(): Promise<string> {
  const results = path.resolve(__dirname, '../test-results');
  await mkdir(results, { recursive: true });
  return mkdtemp(path.join(results, 'media-'));
}
async function start(folder: string, options: Parameters<typeof startDaemon>[0] = {}): Promise<Daemon> {
  return startDaemon({ ...options, seedWith: async (home) => {
    const logs = path.join(home, 'claude', 'projects', '-shop');
    await mkdir(logs, { recursive: true });
    const sample = await readFile(path.resolve(__dirname, '../../fixtures/claude-code/v2.1/session_sample.jsonl'), 'utf8');
    await writeFile(path.join(logs, '11111111-1111-4111-8111-111111111111.jsonl'), sample.replaceAll('"/workspace/sample-project"', JSON.stringify(folder)));
    const [bin, models] = [path.join(home, 'whisper.cpp', 'build', 'bin'), path.join(home, 'models')];
    await mkdir(bin, { recursive: true });
    await mkdir(models, { recursive: true });
    await writeFile(path.join(models, 'ggml-tiny.en.bin'), 'x');
    const whisper = path.join(bin, 'whisper-cli');
    await writeFile(whisper, `#!/bin/sh
for it; do [ "$last" = -of ] && out=$it; last=$it; done
echo 'whisper_print_progress_callback: progress =  40%' >&2
while [ -e "$HOME/slow" ]; do sleep 0.1; done
printf 'WEBVTT\\n\\n00:00:00.500 --> 00:00:01.500\\nThe page turns red.\\n' > "$out.vtt"
`);
    await chmod(whisper, 0o755);
  } });
}

const test = base.extend<object, { setup: Setup; daemon: Daemon }>({
  setup: [async ({}, use) => {
    const folder = await scratch();
    const make = (name: string, ...args: string[]) => {
      const done = spawnSync('ffmpeg', ['-v', 'error', '-nostdin', '-y', ...args, path.join(folder, name)]);
      if (done.status !== 0) throw new Error(`${name}: ${done.stderr}`);
    };
    if (!NO_FFMPEG) {
      const picture = ['-f', 'lavfi', '-i', 'testsrc=s=640x360:r=10:d=2[a];color=red:s=640x360:r=10:d=2[b];[a][b]concat'];
      const sound = ['-f', 'lavfi', '-i', 'sine=440:d=4'];
      // Chromium without the paid codecs plays webm.
      make('screen.webm', ...picture, ...sound, '-c:a', 'libvorbis', '-pix_fmt', 'yuv420p');
      make('memo.mp3', ...sound);
      await writeFile(path.join(folder, 'screen.srt'), '1\n00:00:02,500 --> 00:00:03,000\nNow it is red.\n');
    }
    await writeFile(path.join(folder, 'broken.mp4'), 'not a video');
    const daemon = await start(folder);
    await use({ daemon, folder });
    await daemon.stop();
    await rm(folder, { recursive: true, force: true });
  }, { scope: 'worker' }],
  // The console of the shared fixtures opens this daemon.
  daemon: [async ({ setup }, use) => { await use(setup.daemon); }, { scope: 'worker' }],
});

test.beforeEach(async ({ page }) => {
  await page.route('**/app/app.js', (route) => route.fulfill({ path: path.resolve(__dirname, '../../crates/daemon/src/app-ui.js'), contentType: 'text/javascript' }));
  await page.route('**/app/app.css', (route) => route.fulfill({ path: path.resolve(__dirname, '../app-ui/app.css'), contentType: 'text/css' }));
});

/** Opens a chat with a message box and attaches the files. The agent's side is the only thing not real. */
async function attach(page: Page, openApp: () => Promise<void>, files: string[]): Promise<() => string> {
  await page.route(/\/api\/v1\/sessions(\?.*)?$/, async (route) => {
    if (route.request().method() !== 'GET') return route.continue();
    const response = await route.fetch();
    const json = await response.json();
    for (const row of json.sessions ?? json) row.managed = true;
    return route.fulfill({ response, json });
  });
  let sent = '';
  await page.route(/\/api\/v1\/sessions\/[^/]+\/chat(\?.*)?$/, (route) => route.fulfill({ json: sent
    ? [{ event_id: 'u-1', role: 'user', content: sent, tool_name: null, created_at: new Date().toISOString() }] : [] }));
  await page.route(/\/api\/v1\/sessions\/[^/]+\/prompt$/, (route) => {
    sent = route.request().postDataJSON().text;
    return route.fulfill({ json: { type: 'message_ack', sent: true } });
  });
  await openApp();
  await page.locator('.chat-row').first().click();
  await expect(page.getByText('No messages yet')).toBeVisible();
  await page.locator('.composer input[type=file]').setInputFiles(files);
  await expect(page.getByRole('list', { name: 'Attached files' }).getByRole('listitem')).toHaveCount(files.length);
  await page.locator('.composer textarea').fill('What goes wrong here?');
  await page.getByRole('button', { name: 'Send', exact: true }).click();
  return () => sent;
}

async function open(page: Page, name: string) {
  await page.locator('.attach-chip', { hasText: name }).last().click();
  const file = page.getByRole('region', { name: new RegExp(`^File .*${name}$`) });
  await expect(file).toBeVisible();
  return file;
}

const textOf = (sent: string, name: string) => readFile(sent.split('\n').find((it) => it.endsWith(`${name}.noyce.md`))!.slice(2), 'utf8');

test('a screen recording gives the agent sheets and a transcript, and people the exact frame', async ({ page, openApp, setup }) => {
  test.skip(NO_FFMPEG, REASON);
  const sent = await attach(page, openApp, ['screen.webm', 'screen.srt'].map((it) => path.join(setup.folder, it)));
  await expect.poll(sent, { timeout: 30000 }).toContain('Attached files:');
  const text = await textOf(sent(), 'screen.webm');
  expect(text).toContain('screen.webm.sheet-1.jpg');
  expect(text).toMatch(/0:02\.0\d*: a new picture/);
  expect(text).toContain('Now it is red.');
  expect(text).toMatch(/noyce(\.exe)?"? media frame "/);

  const file = await open(page, 'screen.webm');
  await expect(file.getByRole('button', { name: 'Frame at 0:00.25' })).toBeVisible();
  const shown = file.locator('.img-stage img');
  await expect(shown).toHaveAttribute('alt', /frame at 0:00\.00/);
  // A time in the transcript shows the frame that is on screen then, at full size. WebM rounds times.
  await file.locator('.media-line', { hasText: 'Now it is red.' }).getByRole('button').click();
  await expect(shown).toHaveAttribute('alt', /frame at 0:02\.[45]/);
  const colour = await shown.evaluate((it: HTMLImageElement) => {
    const canvas = Object.assign(document.createElement('canvas'), { width: 1, height: 1 });
    canvas.getContext('2d')!.drawImage(it, 320, 180, 1, 1, 0, 0, 1, 1);
    return [it.naturalWidth, it.naturalHeight, ...canvas.getContext('2d')!.getImageData(0, 0, 1, 1).data];
  });
  expect(colour.slice(0, 2)).toEqual([640, 360]);
  expect(colour[2]).toBeGreaterThan(200);
  expect(colour[3]).toBeLessThan(60);
  await file.getByRole('button', { name: 'Next image' }).click();
  await expect(shown).toHaveAttribute('alt', /frame at 0:02\.[67]/);

  await file.getByRole('button', { name: 'Add frame to message' }).click();
  await expect(page.locator('.composer textarea')).toHaveValue(/^The frame at 0:02\.\d+ of `.*screen\.webm`, attached as `screen-frame-\d+\.jpg`:/);
  await expect(page.getByRole('list', { name: 'Attached files' })).toContainText('screen-frame-');

  // The player starts at that frame, and hands back the one it is stopped at.
  await file.getByRole('button', { name: 'Play', exact: true }).click();
  const video = file.locator('video');
  await expect.poll(() => video.evaluate((it: HTMLVideoElement) => it.currentTime)).toBeGreaterThan(2);
  await video.evaluate((it: HTMLVideoElement) => { it.pause(); it.currentTime = 1; });
  await expect.poll(() => video.evaluate((it: HTMLVideoElement) => it.seeking)).toBe(false);
  await file.getByRole('button', { name: 'Show this frame' }).click();
  await expect(shown).toHaveAttribute('alt', /frame at 0:0(0\.9|1\.0)/);

  // What an issue gets.
  const downloads: string[] = [];
  page.on('download', (it) => downloads.push(it.suggestedFilename()));
  await file.getByRole('button', { name: 'Save frames' }).click();
  await file.getByRole('button', { name: 'Save text' }).click();
  await expect.poll(() => downloads.map((it) => it.replace(/^[0-9a-f]{12}-/, ''))).toEqual(['screen.webm.sheet-1.jpg', 'screen.webm.md']);
});

test('speech is written down here, and the person can send before that is done or stop it', async ({ page, openApp, setup }) => {
  test.skip(NO_FFMPEG || process.platform === 'win32', process.platform === 'win32' ? 'the stand-in for whisper.cpp is a shell script' : REASON);
  const slow = path.join(setup.daemon.home, 'slow');
  await writeFile(slow, '');
  const sent = await attach(page, openApp, [path.join(setup.folder, 'memo.mp3')]);
  const status = page.locator('.composer-upload-status');
  await expect(status).toContainText('memo.mp3: Writing down what is said, 40%');
  await status.getByRole('button', { name: 'Send now' }).click();
  await expect.poll(sent).toContain('Attached files:');
  expect(await textOf(sent(), 'memo.mp3')).toContain('still writing down what is said');

  const file = await open(page, 'memo.mp3');
  await expect(file.getByText('Writing down what is said, 40%')).toBeVisible();
  await file.getByRole('button', { name: 'Stop', exact: true }).click();
  await expect(file.getByText('Noyce was stopped before it had read all of this file.')).toBeVisible();
  expect(await textOf(sent(), 'memo.mp3')).toContain('stopped before');
  await rm(slow);
  await file.getByRole('button', { name: 'Read it again' }).click();
  await expect(file.getByText('The page turns red.')).toBeVisible();
});

test('the transcript of a recording says it is made by a model', async ({ page, openApp, setup }) => {
  test.skip(NO_FFMPEG || process.platform === 'win32', process.platform === 'win32' ? 'the stand-in for whisper.cpp is a shell script' : REASON);
  const sent = await attach(page, openApp, [path.join(setup.folder, 'memo.mp3')]);
  await expect.poll(sent, { timeout: 30000 }).toContain('Attached files:');
  const file = await open(page, 'memo.mp3');
  await expect(file.getByText('The page turns red.')).toBeVisible();
  await expect(file.getByText('It may contain mistakes')).toBeVisible();
  await file.getByRole('button', { name: 'Play', exact: true }).click();
  await expect.poll(() => file.locator('video').evaluate((it: HTMLVideoElement) => it.duration)).toBeGreaterThan(3.5);
});

test('a damaged file is said in plain words', async ({ page, openApp, setup }) => {
  test.skip(NO_FFMPEG, REASON);
  const sent = await attach(page, openApp, [path.join(setup.folder, 'broken.mp4')]);
  await expect.poll(sent).toContain('Attached files:');
  const file = await open(page, 'broken.mp4');
  await expect(file.getByText('It is damaged or incomplete')).toBeVisible();
  await expect(file.getByRole('button', { name: 'Retry' })).toBeVisible();
});

test('the viewer fits a phone and passes WCAG AA in both themes', async ({ page, openApp, setup }) => {
  test.skip(NO_FFMPEG, REASON);
  const files = ['screen.webm', 'screen.srt', ...(process.platform === 'win32' ? [] : ['memo.mp3'])];
  const sent = await attach(page, openApp, files.map((it) => path.join(setup.folder, it)));
  await expect.poll(sent, { timeout: 30000 }).toContain('Attached files:');
  for (const size of [{ width: 1440, height: 900 }, { width: 390, height: 844 }]) {
    await page.setViewportSize(size);
    if (size.width < 720) await page.getByRole('button', { name: 'Back to chat' }).click();
    for (const name of files.filter((it) => !it.endsWith('.srt'))) {
      const file = await open(page, name);
      await expect(file.locator('.media-line').first()).toBeVisible();
      if (name === 'screen.webm') {
        await file.getByRole('button', { name: 'Frame at 0:00.50' }).click();
        await expect(file.locator('.img-stage img')).toHaveAttribute('alt', /0:00\.[45]/);
      }
      // The frame that was chosen is in view, and so is the top of the pane.
      if (name === 'screen.webm') await expect(file.locator('.img-stage')).toBeInViewport({ ratio: 0.9 });
      await expect(file.getByRole('button', { name: 'Close file' })).toBeInViewport();
      const over = await file.locator('.doc-view').evaluate((el) => el.scrollWidth - el.clientWidth);
      expect(over, name).toBeLessThanOrEqual(0);
      for (const theme of ['dark', 'light']) {
        await setTheme(page, theme);
        const result = await new AxeBuilder({ page }).include('.doc-view').withTags(['wcag2a', 'wcag2aa', 'wcag22aa']).analyze();
        expect(result.violations, `${name} ${theme} ${size.width}`).toEqual([]);
        if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/${name}-${theme}-${size.width}.png` });
      }
      await file.getByRole('button', { name: 'Close file' }).click();
    }
  }
});

test.describe('without ffmpeg', () => {
  test('the person and the agent are told which command installs it', async ({ page, setup }) => {
    test.skip(process.platform !== 'linux', 'only here the usual install folders are surely empty');
    const daemon = await start(setup.folder, { noAgents: true });
    try {
      const sent = await attach(page, async () => { await page.goto(daemon.consoleUrl); }, [path.join(setup.folder, 'broken.mp4')]);
      await expect.poll(sent).toContain('Attached files:');
      await expect(page.locator('.composer-command-notice')).toContainText('sudo apt install ffmpeg');
      expect(await textOf(sent(), 'broken.mp4')).toContain('sudo apt install ffmpeg');
      const file = await open(page, 'broken.mp4');
      await expect(file.getByText('ffmpeg is not installed on this computer')).toBeVisible();
      await expect(file.getByRole('button', { name: 'Copy command' })).toBeVisible();
      await setTheme(page, 'dark');
      if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/missing-1440.png` });
    } finally {
      await daemon.stop();
    }
  });
});
