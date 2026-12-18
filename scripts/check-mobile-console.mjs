// Phone-size check of the hosted console (/console, which /remote redirects to): signed out it
// offers sign-in, and signed in with no desktop shared it says how to share one.
// Usage: node scripts/check-mobile-console.mjs <local-site>
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { createRequire } from 'node:module';
const { chromium } = createRequire(new URL('../web/package.json', import.meta.url))('@playwright/test');
const site = process.argv[2];
if (!site) throw Error('Usage: check-mobile-console.mjs <local-site>');
// The account project the site was built with: web/.env.local when it sets one, otherwise the
// public default in web/lib/supabase.ts.
const env=await readFile(new URL('../web/.env.local',import.meta.url),'utf8').catch(()=>'');
const lib=await readFile(new URL('../web/lib/supabase.ts',import.meta.url),'utf8');
const project=(env.match(/NEXT_PUBLIC_SUPABASE_URL\s*=\s*["']?https:\/\/([^.]+)/)||lib.match(/https:\/\/([a-z0-9]+)\.supabase\.co/))?.[1];
assert.ok(project,'account project found');
const browser = await chromium.launch({executablePath:process.env.NOYCE_TEST_BROWSER,headless:true});
const phone = {viewport:{width:390,height:844},isMobile:true,hasTouch:true};
const fits = page => page.evaluate(() => document.documentElement.scrollWidth <= innerWidth);
const failures=[];
try {
  const page=await browser.newPage(phone);
  await page.goto(`${site}/remote`);
  assert.equal(new URL(page.url()).pathname,'/console','/remote opens the console');
  await page.getByRole('heading',{name:'Sign in to reach your desktop'}).waitFor();
  try {
    assert.equal(await page.getByRole('link',{name:'Sign in',exact:true}).getAttribute('href'),'/auth');
    assert.equal(await fits(page),true,'signed-out console fits a phone');
  } catch(error){failures.push(`Signed-out phone console must offer sign-in: ${error.message}`);}
  await page.close();

  const context=await browser.newContext(phone);
  await context.addInitScript(project=>{
    localStorage.setItem(`sb-${project}-auth-token`,JSON.stringify({access_token:'test-token',refresh_token:'test-refresh',expires_at:Math.floor(Date.now()/1000)+3600,expires_in:3600,token_type:'bearer',user:{id:'00000000-0000-4000-8000-000000000001',aud:'authenticated',role:'authenticated',email:'test@example.invalid'}}));
  },project);
  // Signed in, but the account has no desktop sharing Remote.
  await context.route('https://*.supabase.co/**',route=>{
    const path=new URL(route.request().url()).pathname;
    if(path.includes('/auth/v1/')) return route.fulfill({contentType:'application/json',body:JSON.stringify({id:'00000000-0000-4000-8000-000000000001',aud:'authenticated',role:'authenticated',email:'test@example.invalid'})});
    return route.fulfill({contentType:'application/json',body:'[]'});
  });
  const console_=await context.newPage();
  await console_.goto(`${site}/console`);
  try {
    await console_.getByText('No desktop is shared with this account yet. On your desktop, open Settings, Devices and phone.').first().waitFor({timeout:15000});
    assert.equal(await console_.getByRole('heading',{name:'Sign in to reach your desktop'}).count(),0,'a signed-in phone is not asked to sign in');
    assert.equal(await fits(console_),true,'signed-in console fits a phone');
  } catch(error){failures.push(`Missing desktop must say how to share one: ${error.message}`);}
  await context.close();
  assert.deepEqual(failures,[]);
  console.log('PASS: /remote opens the phone console; signed out offers sign-in; no shared desktop says how to share one');
} finally { await browser.close(); }
