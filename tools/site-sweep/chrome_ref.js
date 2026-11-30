// Reference measurement: the same "visible text chars / elements" metric in headless Chromium
// (mobile viewport), for comparison with the Tangent engine (load_page). Usage: node chrome_ref.js <url>
const { chromium, devices } = require('playwright');
(async () => {
  const proxy = process.env.HTTPS_PROXY ? { server: process.env.HTTPS_PROXY } : undefined;
  const browser = await chromium.launch({ proxy });
  const ctx = await browser.newContext({ ...devices['Pixel 7'] });
  const page = await ctx.newPage();
  let out = 'ERR';
  try {
    await page.goto(process.argv[2], { waitUntil: 'load', timeout: 30000 });
    await page.waitForTimeout(3000);
    out = await page.evaluate(() => (function(){const b=document.body;if(!b)return 0;const L=(e)=>e.textContent.replace(/\s+/g,' ').trim().length;let n=L(b);for(const e of b.querySelectorAll('script,style,noscript,template'))n-=L(e);return Math.max(n,0)})() + ' text chars, ' + document.querySelectorAll('*').length + ' elements');
  } catch (e) { out = 'ERR ' + e.message.split('\n')[0]; }
  console.log(out);
  await browser.close();
})();
