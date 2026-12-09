import { defineConfig } from '@playwright/test';

// Remote harness specs (scripts/remote-harness). Run through `node scripts/remote-harness/run.mjs`,
// which brings up the local services and points HARNESS_STATE at their description.
const viewports = [
  { name: 'phone-375x812', viewport: { width: 375, height: 812 } },
  { name: 'tablet-768x1024', viewport: { width: 768, height: 1024 } },
];

export default defineConfig({
  testDir: './remote-e2e',
  testMatch: '**/*.spec.ts',
  fullyParallel: false,
  workers: 1,
  retries: 0,
  timeout: 240_000,
  expect: { timeout: 30_000 },
  reporter: [['list'], ['json', { outputFile: process.env.HARNESS_OUT ? `${process.env.HARNESS_OUT}/playwright-report.json` : 'remote-e2e-report.json' }]],
  outputDir: process.env.HARNESS_OUT ? `${process.env.HARNESS_OUT}/playwright-output` : 'remote-e2e-output',
  projects: viewports.map(({ name, viewport }) => ({
    name,
    use: { viewport, hasTouch: true, isMobile: false, trace: 'retain-on-failure', actionTimeout: 30_000 },
  })),
});
