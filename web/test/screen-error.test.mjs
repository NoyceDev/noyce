import assert from 'node:assert/strict';
import test from 'node:test';
import { register } from 'node:module';

register('./ts-resolve-hook.mjs', import.meta.url);
const { errorRecord } = await import(new URL('../app-ui/ui/screen-error.ts', import.meta.url));

const thrown = (name, message, stack) => Object.assign(new Error(message), { name, stack });

test('a screen error keeps its kind and places, never its words', () => {
  const words = 'Unexpected token \'S\', "Send the secret at app.js:1:1" is not valid JSON';
  const record = errorRecord('message', thrown('SyntaxError', words, `SyntaxError: ${words}\n    at JSON.parse (<anonymous>)\n    at Rt (http://127.0.0.1:41738/app/app.js:12:3456)\n    at http://127.0.0.1:41738/app/app.js?v=2:9:10`));
  assert.deepEqual(record, { where: 'message', kind: 'SyntaxError', at: ['app.js:12:3456', 'app.js:9:10'] });
});

test('words over several lines that look like a stack are left out', () => {
  const words = 'first\n    at home (secret-plan.js:1:2)';
  const record = errorRecord('view', thrown('Error', words, `Error: ${words}\n    at Rt (http://127.0.0.1:41738/app/app.js:12:3456)`));
  assert.deepEqual(record.at, ['app.js:12:3456']);
});

test('the number of a React error is kept, what it is about is not', () => {
  const record = errorRecord('app', thrown('Error', 'Minified React error #31; visit https://react.dev/errors/31?args[]=secret', 'Error\n    at a (http://127.0.0.1/app/app.js:1:2)'));
  assert.deepEqual(record, { where: 'app', kind: 'Error', react: 31, at: ['app.js:1:2'] });
});

test('something thrown that is no error, and a name with words in it, still make a record', () => {
  assert.deepEqual(errorRecord('view', 'my secret'), { where: 'view', kind: 'Unknown', at: [] });
  assert.equal(errorRecord('view', thrown('my secret', '', '')).kind, 'Error');
});
