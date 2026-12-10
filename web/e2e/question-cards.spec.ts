import { test, expect } from './fixtures';

test('an agent question is answered on a card and sends only fitting answers', async ({ page, openApp }) => {
  await openApp();
  await page.locator('.chat-row').first().click();
  const chatId = decodeURIComponent(new URL(page.url()).hash.split('/').at(-1)!);
  const answers: unknown[] = [];
  const decisions: unknown[] = [];
  await page.route('**/api/v1/approvals', (route) => route.fulfill({ json: { items: answers.length || decisions.length ? [] : [{
    id: 'question-1', session_id: chatId, agent: 'codex', tool: 'Question', summary: '', questions: [
      { id: 'db', header: 'Database', text: 'Which database?', multi: false, free_text: true, options: [{ label: 'Postgres', description: 'Server' }, { label: 'SQLite', description: 'One file' }] },
      { id: 'checks', text: 'Which checks?', multi: true, free_text: false, options: [{ label: 'Lint' }, { label: 'Tests' }] },
    ],
  }] } }));
  await page.route('**/api/v1/approvals/question-1/answer', (route) => { answers.push(route.request().postDataJSON()); return route.fulfill({ json: { ok: true } }); });
  await page.route('**/api/v1/approvals/question-1/decision', (route) => { decisions.push(route.request().postDataJSON()); return route.fulfill({ json: { ok: true } }); });
  await page.reload();

  const card = page.getByRole('group', { name: 'The agent is asking' });
  await expect(card).toContainText('Which database?');
  await expect(card).toContainText('One file');
  // No blind allow: the card offers only answers and skip.
  await expect(card.getByRole('button', { name: 'Allow' })).toHaveCount(0);
  const send = card.getByRole('button', { name: 'Send answer' });
  await expect(send).toBeDisabled();
  await card.getByRole('radio', { name: /Something else/ }).check();
  await card.getByRole('textbox', { name: 'Your answer to: Which database?' }).fill('DuckDB');
  await expect(send).toBeDisabled();
  await card.getByRole('checkbox', { name: /Lint/ }).check();
  await card.getByRole('checkbox', { name: /Tests/ }).check();
  await send.click();
  await expect.poll(() => answers).toEqual([{ answers: [
    { question_id: 'db', values: ['DuckDB'] },
    { question_id: 'checks', values: ['Lint', 'Tests'] },
  ] }]);
  await expect(card).toHaveCount(0);
  expect(decisions).toEqual([]);
});

test('skipping a question sends a deny, never an allow', async ({ page, openApp }) => {
  await openApp();
  await page.locator('.chat-row').first().click();
  const chatId = decodeURIComponent(new URL(page.url()).hash.split('/').at(-1)!);
  const decisions: unknown[] = [];
  await page.route('**/api/v1/approvals', (route) => route.fulfill({ json: { items: decisions.length ? [] : [{
    id: 'question-2', session_id: chatId, agent: 'claude-code', tool: 'AskUserQuestion', summary: '',
    questions: [{ id: 'Which?', text: 'Which?', multi: false, free_text: true, options: [{ label: 'A' }] }],
  }] } }));
  await page.route('**/api/v1/approvals/question-2/decision', (route) => { decisions.push(route.request().postDataJSON()); return route.fulfill({ json: { ok: true } }); });
  await page.reload();
  await page.getByRole('group', { name: 'The agent is asking' }).getByRole('button', { name: 'Skip' }).click();
  await expect.poll(() => decisions).toEqual([{ decision: 'deny', scope: 'once' }]);
});

// Issue: a question card and a "waiting for you, Answer in terminal" banner showed together,
// asking the same thing twice and pointing two ways.
test('a question card on screen hides the banner that sends you to the terminal', async ({ page, openApp }) => {
  await openApp();
  await page.locator('.chat-row').first().click();
  const chatId = decodeURIComponent(new URL(page.url()).hash.split('/').at(-1)!);
  let asking = true;
  await page.route('**/api/v1/approvals', (route) => route.fulfill({ json: { items: asking ? [{
    id: 'question-3', session_id: chatId, agent: 'claude-code', tool: 'AskUserQuestion', summary: '',
    questions: [{ id: 'Which?', text: 'Which?', multi: false, free_text: true, options: [{ label: 'A' }] }],
  }] : [] } }));
  await page.route('**/api/v1/command', (route) => {
    const body = route.request().postDataJSON?.() ?? {};
    if (body.type === 'setup') return route.fulfill({ json: { type: 'setup', session_id: body.session_id, blocker: 'setup', agent: 'Claude Code', folder: '', limit_message: null, busy: null } });
    return route.continue();
  });
  await page.reload();
  await expect(page.getByRole('group', { name: 'The agent is asking' })).toBeVisible();
  await expect(page.getByText('Claude Code is waiting for you')).toHaveCount(0);
  // With no card to answer, the terminal is the only way, so the banner comes back.
  asking = false;
  await page.reload();
  await expect(page.getByText('Claude Code is waiting for you')).toBeVisible();
});
