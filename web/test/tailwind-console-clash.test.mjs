import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import path from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';

// The phone app and noyce.dev/console load the console on the website, next to its Tailwind
// utilities. A utility named like a console class restyles the console there and nowhere else.
const web = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const require = createRequire(import.meta.url);
const postcss = require('postcss');
const tailwind = require('tailwindcss');
const config = require('../tailwind.config.js');

const classes = (root) => {
  const names = new Set();
  root.walkRules((rule) => { for (const hit of rule.selector.matchAll(/\.(-?[a-zA-Z_][\w-]*)(?![\w\\-])/g)) names.add(hit[1]); });
  return names;
};

test('no website utility has the name of a console class', async () => {
  const content = config.content.map((glob) => path.join(web, glob));
  const site = await postcss([tailwind({ ...config, content })]).process('@tailwind components;@tailwind utilities;', { from: undefined });
  const utilities = classes(site.root);
  assert.ok(utilities.has('flex'), 'the site has utilities to compare');
  const console_ = classes(postcss.parse(readFileSync(path.join(web, 'app-ui/app.css'), 'utf8')));
  assert.deepEqual([...utilities].filter((name) => console_.has(name)), [], 'add these to blocklist in tailwind.config.js, or rename them');
});
