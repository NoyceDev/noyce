import assert from 'node:assert/strict';
import test from 'node:test';

const {
  desktopAccountState,
  onDesktopAccountChanged,
  notifyDesktopAccountChanged,
} = await import(new URL('../app-ui/ui/account-status.ts', import.meta.url));

test('desktopAccountState classifies loading, signed-in, signed-out, and error states without leaking tokens', () => {
  assert.deepEqual(desktopAccountState(null), {
    status: 'loading',
    email: null,
    error: '',
  });
  assert.deepEqual(desktopAccountState({ paired: false, email: null }), {
    status: 'signed-out',
    email: null,
    error: '',
  });
  assert.deepEqual(
    desktopAccountState({ paired: true, email: ' dev@example.com ', access_token: 'secret-tok' }),
    {
      status: 'signed-in',
      email: 'dev@example.com',
      error: '',
    },
  );
  assert.deepEqual(desktopAccountState({ paired: true, email: '' }), {
    status: 'signed-in',
    email: null,
    error: '',
  });
  assert.deepEqual(desktopAccountState(null, 'Could not reach desktop'), {
    status: 'error',
    email: null,
    error: 'Could not reach desktop',
  });
});

test('notifyDesktopAccountChanged notifies active listeners and stops after unsubscribe', () => {
  let count = 0;
  const off = onDesktopAccountChanged(() => { count += 1; });
  notifyDesktopAccountChanged();
  assert.equal(count, 1);
  off();
  notifyDesktopAccountChanged();
  assert.equal(count, 1);
});
