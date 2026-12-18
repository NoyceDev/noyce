// Phone-size check of the account pages: the sign-in form's password visibility and account tasks,
// and that signing out in the console clears the local session even when the server refuses.
// Usage: node scripts/check-account-ux.mjs <site>
import assert from 'node:assert/strict';
import {readFile} from 'node:fs/promises';
import {createRequire} from 'node:module';
const {chromium}=createRequire(new URL('../web/package.json', import.meta.url))('@playwright/test');
const site=process.argv[2];
if (!site) throw Error('Usage: node scripts/check-account-ux.mjs <site>');
const browser=await chromium.launch(process.env.NOYCE_TEST_BROWSER ? {executablePath:process.env.NOYCE_TEST_BROWSER} : {});
// The account project the site was built with: web/.env.local when it sets one, otherwise the
// public default in web/lib/supabase.ts.
const env=await readFile(new URL('../web/.env.local',import.meta.url),'utf8').catch(()=>'');
const lib=await readFile(new URL('../web/lib/supabase.ts',import.meta.url),'utf8');
const project=(env.match(/NEXT_PUBLIC_SUPABASE_URL\s*=\s*["']?https:\/\/([^.]+)/)||lib.match(/https:\/\/([a-z0-9]+)\.supabase\.co/))?.[1];
assert.ok(project,'account project found');
const TOKEN_KEY=`sb-${project}-auth-token`;
try {
  const page=await browser.newPage({viewport:{width:390,height:844}});
  await page.goto(`${site}/auth`);
  const password=page.locator('#auth-password');
  await password.fill('example-password');
  assert.equal(await password.getAttribute('autocomplete'),'current-password');
  await page.getByRole('button',{name:'Show',exact:true}).click();
  assert.equal(await password.getAttribute('type'),'text');
  await page.getByRole('button',{name:'Hide',exact:true}).click();
  assert.equal(await password.getAttribute('type'),'password');
  await page.getByRole('group',{name:'Account action'}).getByRole('button',{name:'Create account',exact:true}).click();
  assert.equal(await page.getByRole('heading',{name:'Create account'}).isVisible(),true);
  assert.equal(await password.getAttribute('autocomplete'),'new-password');
  await page.getByRole('group',{name:'Account action'}).getByRole('button',{name:'Reset password',exact:true}).click();
  assert.equal(await page.getByRole('heading',{name:'Reset password'}).isVisible(),true);
  assert.equal(await password.count(),0);
  assert.equal(await page.getByRole('button',{name:'Send reset link'}).isVisible(),true);
  await page.close();

  const context=await browser.newContext({viewport:{width:390,height:844}});
  await context.addInitScript(key=>{
    if(sessionStorage.getItem('seeded')) return;
    sessionStorage.setItem('seeded','1');
    localStorage.setItem(key,JSON.stringify({access_token:'test-token',refresh_token:'test-refresh',expires_at:Math.floor(Date.now()/1000)+3600,expires_in:3600,token_type:'bearer',user:{id:'00000000-0000-4000-8000-000000000001',aud:'authenticated',role:'authenticated',email:'test@example.invalid'}}));
  },TOKEN_KEY);
  await context.route('https://*.supabase.co/**',route=>{
    const path=new URL(route.request().url()).pathname;
    if(path.endsWith('/logout')) return route.fulfill({status:400,contentType:'application/json',body:JSON.stringify({message:'Unavailable'})});
    if(path.includes('/auth/v1/')) return route.fulfill({contentType:'application/json',body:JSON.stringify({id:'00000000-0000-4000-8000-000000000001',aud:'authenticated',role:'authenticated',email:'test@example.invalid'})});
    return route.fulfill({contentType:'application/json',body:'[]'});
  });
  const profile=await context.newPage();
  await profile.goto(`${site}/console`);
  await profile.getByRole('button',{name:'Settings'}).first().click();
  await profile.getByRole('navigation',{name:'Settings sections'}).getByRole('button',{name:'Account',exact:true}).click();
  await profile.getByText('test@example.invalid',{exact:true}).waitFor();
  await profile.getByRole('button',{name:'Sign out',exact:true}).click();
  await profile.waitForURL(url=>url.pathname==='/auth');
  assert.equal(await profile.evaluate(key=>localStorage.getItem(key),TOKEN_KEY),null,'a refused server sign-out still clears the local session');
  await context.close();
  console.log('PASS: password visibility, account task changes and sign-out that clears the local session');
} finally { await browser.close(); }
