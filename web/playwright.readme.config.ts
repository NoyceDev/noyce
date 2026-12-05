import { defineConfig } from '@playwright/test';

// Records the README feature clips from the website demo (app-ui/data/demo.ts, no daemon).
// Never part of the e2e gate: tests live in ./readme-record and use *.record.ts, which neither
// playwright.config.ts (e2e/*.spec.ts) nor the unit tests (test/*.test.mjs) match.
// Run: NOYCE_README_URL=http://127.0.0.1:3000 npx playwright test -c playwright.readme.config.ts
export default defineConfig({
  testDir: './readme-record',
  testMatch: '**/*.record.ts',
  workers: 1,
  timeout: 120_000,
  outputDir: (process.env.NOYCE_README_OUT || './readme-record/out') + '/pw-tmp',
  reporter: 'list',
});
