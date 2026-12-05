import { click, hold, mark, openDaemon, test } from './lib';

// First run: each agent is checked, and a missing step shows the command that fixes it.
test('onboarding', async ({ page, fresh }) => {
  await openDaemon(page, fresh);
  mark();
  await hold(page, 6500);
});
