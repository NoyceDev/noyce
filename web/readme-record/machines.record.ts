import { click, hold, mark, openDaemon, test, typeSlow } from './lib';
import { fakeMachine } from './machines-fake';

// Agents on an SSH machine: Settings > Machines lists what is set up there, a full terminal opens on
// it, and Run in terminal types a sign-in command into that shell. The machine is made up
// ("build-box" at a documentation address); its replies are answered here, nothing connects.
test('machines', async ({ page, daemon }) => {
  await fakeMachine(page);
  // Settings scrolls under its sticky title; without this the line above the title peeks through
  // the body's top padding while the terminal is in view (reported, not part of the feature).
  await page.addInitScript(() => document.addEventListener('DOMContentLoaded', () => {
    const css = document.createElement('style');
    css.textContent = '.set-head{top:-28px}';
    document.head.appendChild(css);
  }));
  await openDaemon(page, daemon);
  await click(page, page.getByRole('button', { name: 'Settings', exact: true }).first(), 700);
  await click(page, page.getByRole('button', { name: 'Machines', exact: true }).first(), 900);
  await page.getByRole('list', { name: 'Agents on build-box' }).waitFor();
  mark();
  await hold(page, 1300);
  await click(page, page.getByRole('button', { name: 'Terminal', exact: true }), 1200);
  const term = page.getByLabel('Terminal on build-box', { exact: true });
  await term.locator('.xterm').click();
  await typeSlow(page, 'git status -sb', 50);
  await page.keyboard.press('Enter');
  await hold(page, 1200);
  await click(page, page.getByRole('button', { name: 'Run the Codex sign-in command in a terminal on build-box' }), 600);
  await hold(page, 2400);
});
