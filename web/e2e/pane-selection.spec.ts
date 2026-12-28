import {test,expect} from '@playwright/test';
import {readFileSync} from 'node:fs';
import path from 'node:path';
import ts from 'typescript';
test('Select All stays in the clicked file or pane and preserves editable fields',async({page})=>{
  await page.setContent('<aside>Outside</aside><section data-pane="one"><h2>Toolbar</h2><div class="file-body"><pre>const answer = 42;</pre></div><input value="draft words"><div contenteditable="true">Editable note</div><div class="monaco-editor" tabindex="0">Editor</div></section><section data-pane="two"><p>Other pane</p></section>');
  const code=ts.transpileModule(readFileSync(path.resolve(__dirname,'../app-ui/ui/pane-selection.ts'),'utf8'),{compilerOptions:{module:ts.ModuleKind.CommonJS,target:ts.ScriptTarget.ES2022}}).outputText;
  await page.addScriptTag({content:'var exports={};'+code+';exports.installPaneSelection();'});
  for(const mod of ['Control','Meta']){
   await page.locator('pre').click();
   await page.keyboard.press(mod+'+a');
   expect(await page.evaluate(()=>getSelection()?.toString())).toBe('const answer = 42;');
  }
  await page.locator('[data-pane="two"] p').click();
  await page.keyboard.press('Control+a');
  expect(await page.evaluate(()=>getSelection()?.toString())).toBe('Other pane');
  await page.locator('input').click();
  await page.keyboard.press('Control+a');
  expect(await page.locator('input').evaluate(el=>{const input=el as HTMLInputElement;return input.value.slice(input.selectionStart ?? 0,input.selectionEnd ?? 0);})).toBe('draft words');
  await page.locator('[contenteditable]').click();
  await page.keyboard.press('Control+a');
  expect(await page.evaluate(()=>getSelection()?.toString())).toBe('Editable note');
  await page.locator('.monaco-editor').focus();
  expect(await page.locator('.monaco-editor').evaluate(el=>{
    const event=new KeyboardEvent('keydown',{key:'a',ctrlKey:true,bubbles:true,cancelable:true});
    return el.dispatchEvent(event);
  })).toBe(true);
  await page.locator('pre').click();
  await page.keyboard.press('Control+a');
  expect(await page.evaluate(()=>getSelection()?.toString())).toBe('const answer = 42;');
});
