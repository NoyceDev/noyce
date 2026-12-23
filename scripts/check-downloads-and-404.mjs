import assert from 'node:assert/strict';
import {createRequire} from 'node:module';
import {mkdir} from 'node:fs/promises';
const {chromium}=createRequire(new URL('../web/package.json', import.meta.url))('@playwright/test');
const site=process.argv[2];
if(!site)throw Error('Usage: node scripts/check-downloads-and-404.mjs <site>');
const browser=await chromium.launch(process.env.NOYCE_TEST_BROWSER?{executablePath:process.env.NOYCE_TEST_BROWSER}:{});
const fits=page=>page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth);
// The first link of each platform, and the shape every one of its download links must have.
const platforms={
  Windows:{first:/^\/downloads\/Noyce-Setup\.exe$/},
  macOS:{first:/^\/downloads\/Noyce-[\d.]+-arm64\.dmg$/},
  Linux:{first:/^\/downloads\/noyce-desktop_[\d.]+_amd64\.deb$/},
  Android:{first:/^\/downloads\/noyce-android-[\d.]+\.apk$/},
};
try{
  const page=await browser.newPage();
  await mkdir('.tmp/downloads-404-verification',{recursive:true});
  for(const width of [320,390,1440])for(const theme of ['dark','light']){
    await page.setViewportSize({width,height:900});
    await page.emulateMedia({colorScheme:theme});
    await page.goto(`${site}/downloads`);
    const panel=page.getByRole('tabpanel');
    for(const [platform,{first}] of Object.entries(platforms)){
      await page.getByRole('tab',{name:platform,exact:true}).click();
      await page.getByRole('tabpanel',{name:platform,exact:true}).locator('summary').click();
      const hrefs=await panel.locator('a.pm-dl').evaluateAll(links=>links.map(link=>link.getAttribute('href')));
      assert.ok(hrefs.length>0,`${platform} offers a download`);
      assert.match(hrefs[0],first,`${platform} leads with its main package`);
      for(const href of hrefs)assert.match(href,/^\/downloads\/[\w.-]+$/,`${platform} links stay on /downloads`);
      assert.match(await panel.getByRole('link',{name:'SHA-256 checksums'}).getAttribute('href'),/^\/downloads\/SHA256SUMS-v[\d.]+\.txt$/);
    }
    await page.getByRole('tab',{name:'Windows',exact:true}).click();
    await panel.locator('summary').click();
    assert.match(await page.getByRole('link',{name:'Windows command line',exact:true}).getAttribute('href'),/^\/downloads\/Noyce-v[\d.]+-windows-x64.zip$/);
    const legal=page.getByText('By downloading, you agree to the',{exact:false});
    assert.equal(await legal.evaluate(node=>getComputedStyle(node).display),'block','legal text keeps ordinary inline flow');
    assert.equal(await fits(page),true);
    await page.screenshot({path:`.tmp/downloads-404-verification/downloads-${theme}-${width}.png`,fullPage:true});
    const response=await page.goto(`${site}/this-page-does-not-exist`);
    assert.equal(response.status(),404);
    await page.getByRole('heading',{name:/This page isn.t here/}).waitFor();
    const recovery=page.getByRole('navigation',{name:'Page recovery'});
    for(const href of ['/','/downloads','/docs'])assert.ok(await recovery.locator(`a[href="${href}"]`).count(),`404 links to ${href}`);
    assert.equal(await fits(page),true);
    await page.screenshot({path:`.tmp/downloads-404-verification/404-${theme}-${width}.png`,fullPage:true});
  }
  await page.goto(`${site}/docs`);
  await page.getByRole('tab',{name:'Windows',exact:true}).click();
  assert.equal(await page.getByRole('link',{name:/^Download for Windows$/}).getAttribute('href'),'/downloads/Noyce-Setup.exe');
  console.log('PASS: downloads for every platform, inline legal text and themed responsive HTTP 404 recovery');
}finally{await browser.close();}
