import path from 'node:path';
import type { Page } from '@playwright/test';
import { click, hold, mark, openDaemon, test, typeSlow } from './lib';
import { SCRATCH } from './repo';

// Where the made-up clone would be: a folder nobody chose a trust level for, so the question shows.
const REPO = path.join(SCRATCH, 'repos', 'github.com', 'acme', 'storefront');

// Start a chat from a repository: pick it from the GitHub list, watch it clone, answer the project
// trust question, and the agent starts. The repository commands are answered here: nothing is
// cloned or fetched, and the clip ends while the agent starts, so no agent runs.
const LABELS = ['Reach the machine', 'Check the agent', 'Check Git, disk space and sign-in', 'Clone or find the repository', 'Fetch the branch', "Create the chat's worktree", 'Start the agent'];
const IDS = ['host', 'agent', 'checks', 'clone', 'fetch', 'worktree', 'launch'];
// The same wording the daemon writes for each step (repo_prep.rs).
const DETAIL = ['This computer is ready.', 'The agent is ready.', 'git version 2.47.1, using your GitHub sign-in.',
  'Cloned into ~/noyce/repos/github.com/acme/storefront. Edits that were not pushed from another computer are not included.',
  'Fetched main at 0b700ba.', 'Branch noyce/offer-saved-addresses in ~/.noyce/worktrees/storefront/offer-saved-addresses. Setup scripts in the repository were not run.', '']; 

function prep(doneUpTo: number, extra: Record<string, unknown> = {}) {
  const done = doneUpTo >= IDS.length;
  return {
    id: 'prep-1',
    phase: done ? 'done' : 'running',
    steps: IDS.map((id, i) => ({
      id, label: LABELS[i],
      state: i < doneUpTo ? 'done' : i === doneUpTo ? 'running' : 'pending',
      detail: i < doneUpTo ? DETAIL[i] : '',
      output: i === doneUpTo && id === 'clone' ? 'Receiving objects:  64% (1210/1890), 3.1 MiB | 9.8 MiB/s' : '',
    })),
    error: null,
    repo: { provider: 'github', display: 'acme/storefront', clone_url: 'https://github.com/acme/storefront.git' },
    machine: 'This computer', branch: 'main', clone_path: REPO, worktree_path: null, session_id: null, attempts: 1,
    ...extra,
  };
}

const REPOS = [
  { provider: 'github', full_name: 'acme/storefront', owner: 'acme', name: 'storefront', clone_url: 'https://github.com/acme/storefront.git', default_branch: 'main', private: true, updated_at: '2026-12-04T00:00:00Z' },
  { provider: 'github', full_name: 'acme/billing-service', owner: 'acme', name: 'billing-service', clone_url: 'https://github.com/acme/billing-service.git', default_branch: 'main', private: true, updated_at: '2026-12-02T00:00:00Z' },
  { provider: 'github', full_name: 'acme/docs-site', owner: 'acme', name: 'docs-site', clone_url: 'https://github.com/acme/docs-site.git', default_branch: 'main', private: false, updated_at: '2026-11-28T00:00:00Z' },
  { provider: 'github', full_name: 'demo/dotfiles', owner: 'demo', name: 'dotfiles', clone_url: 'https://github.com/demo/dotfiles.git', default_branch: 'main', private: false, updated_at: '2026-11-11T00:00:00Z' },
];

async function fakeRepos(page: Page) {
  const steps = [prep(2), prep(3), prep(3), prep(5), prep(6, { waiting_trust: REPO })];
  let polled = 0;
  let continued = false;
  await page.route('**/api/v1/command', async (route) => {
    const body = route.request().postDataJSON() as Record<string, unknown>;
    const type = String(body.type || '');
    if (!type.startsWith('repo_')) return route.fallback();
    if (type === 'repo_sources') return route.fulfill({ json: { type, providers: [{ provider: 'github', name: 'GitHub', via: 'connection' }, { provider: 'gitlab', name: 'GitLab', via: 'connection' }] } });
    if (type === 'repo_list') {
      const q = String(body.query || '').toLowerCase();
      return route.fulfill({ json: { type, provider: body.provider, items: body.provider === 'github' ? REPOS.filter((r) => r.full_name.includes(q)) : [], page: 1, has_more: false, owners: ['acme', 'demo'] } });
    }
    if (type === 'repo_branches') return route.fulfill({ json: { type, branches: ['main', 'feat/checkout-a11y'], default_branch: 'main' } });
    if (type === 'repo_prepare') return route.fulfill({ json: { type: 'repo_prep', prep: prep(0) } });
    if (type === 'repo_prep_continue') { continued = true; return route.fulfill({ json: { type: 'repo_prep', prep: prep(6) } }); }
    if (type === 'repo_prep_status') {
      const next = continued ? prep(6) : steps[Math.min(polled++, steps.length - 1)];
      return route.fulfill({ json: { type: 'repo_prep', prep: next } });
    }
    return route.fulfill({ json: { type: 'error', message: 'not in this recording' } });
  });
}

test('repository', async ({ page, daemon }) => {
  await fakeRepos(page);
  await openDaemon(page, daemon);
  mark();
  await hold(page, 700);
  await click(page, page.getByRole('button', { name: /^Folder: / }), 600);
  await click(page, page.getByRole('menuitem', { name: 'Start from a repository...' }), 900);
  await click(page, page.getByRole('searchbox', { name: 'Search GitHub repositories' }), 300);
  await typeSlow(page, 'store', 70);
  await click(page, page.getByRole('listbox', { name: 'GitHub repositories' }).getByRole('option', { name: /acme\/storefront/ }), 700);
  await click(page, page.getByRole('button', { name: 'Use repository' }), 700);
  await click(page, page.locator('.composer textarea'), 300);
  await typeSlow(page, 'Offer saved addresses at checkout.', 28);
  await page.keyboard.press('Enter');
  const dialog = page.getByRole('dialog', { name: /^How should agents work in / });
  await dialog.waitFor({ timeout: 20_000 });
  await hold(page, 900);
  await click(page, dialog.getByRole('radio', { name: /^Trust edits/ }), 900);
  await click(page, dialog.getByRole('button', { name: 'Start chat' }), 400);
  await hold(page, 2600);
});
