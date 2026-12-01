// Verify that feed updates during a scroll do not force a costly inset scan or footer restyle.
// Run with CHROME_PATH=/path/to/chrome node scrollWorkTest.js.
const assert = require('node:assert/strict');
const puppeteer = require('puppeteer-core');
const { buildViewportSpacerScript, buildBottomSpacerScript } = require('./extractScript');

const script = source => source.replace(/^javascript:/, '');

(async () => {
  const browser = await puppeteer.launch({
    executablePath: process.env.CHROME_PATH || '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome',
    headless: true,
    args: ['--no-sandbox'],
    defaultViewport: { width: 412, height: 915, isMobile: true, hasTouch: true },
  });
  try {
    const page = await browser.newPage();
    await page.setContent('<header style="position:fixed;inset:0 0 auto;background:red">News</header>' +
      '<main style="height:6000px"><div id="feed"></div></main><footer>Footer</footer>');
    await page.evaluate(script(buildViewportSpacerScript(48, false)));
    const reads = await page.evaluate(async () => {
      const feed = document.getElementById('feed');
      const sentinel = feed.appendChild(document.createElement('div'));
      const computedStyle = window.getComputedStyle;
      let reads = 0;
      window.getComputedStyle = function (element, pseudo) {
        if (element === sentinel) reads++;
        return computedStyle.call(window, element, pseudo);
      };

      const nextFrame = () => new Promise(resolve => requestAnimationFrame(resolve));
      // Exercise the expensive-page path independently of the CPU running the fixture.
      window.__tangentLastPassCost = Math.max(16, window.__tangentLastPassCost);
      window.__tangentLastHeaderInsetMs = Date.now() - 3000;
      window.scrollTo(0, 100);
      await nextFrame();
      const until = performance.now() + 280;
      while (performance.now() < until) {
        window.scrollBy(0, 8);
        feed.appendChild(document.createElement('div'));
        await nextFrame();
      }
      const duringScroll = reads;
      await new Promise(resolve => setTimeout(resolve, 300));
      return { duringScroll, afterScroll: reads - duringScroll };
    });
    const footerPage = await browser.newPage();
    await footerPage.setContent('<main><div id="feed"></div></main><footer style="background:red">Footer</footer>');
    await footerPage.evaluate(script(buildBottomSpacerScript(64)));
    const footerWork = await footerPage.evaluate(async () => {
      const spacer = document.getElementById('tangent-bottom-scroll-spacer');
      const footer = document.querySelector('footer');
      const computedStyle = window.getComputedStyle;
      let styleReads = 0;
      window.getComputedStyle = function (element, pseudo) {
        if (element === footer) styleReads++;
        return computedStyle.call(window, element, pseudo);
      };
      let styleWrites = 0;
      const observer = new MutationObserver(records => { styleWrites += records.length; });
      observer.observe(spacer, { attributes: true, attributeFilter: ['style'] });
      document.getElementById('feed').appendChild(document.createElement('article'));
      await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
      observer.disconnect();
      return { styleReads, styleWrites };
    });
    console.log('During scroll:', reads.duringScroll, 'full scans. Footer style work:', footerWork);
    assert.equal(reads.duringScroll, 0, 'a costly scan interrupted active scrolling');
    assert.ok(reads.afterScroll > 0, 'the pending scan did not run after scrolling stopped');
    assert.deepEqual(footerWork, { styleReads: 0, styleWrites: 0 }, 'feed updates triggered footer layout work');

    await footerPage.evaluate(() => {
      const replacement = document.createElement('body');
      replacement.innerHTML = '<footer>New route</footer>';
      document.body.replaceWith(replacement);
    });
    await footerPage.waitForFunction(() => document.body.lastElementChild.id === 'tangent-bottom-scroll-spacer');
    await footerPage.evaluate(() => document.body.appendChild(document.createElement('aside')));
    await footerPage.waitForFunction(() => document.body.lastElementChild.id === 'tangent-bottom-scroll-spacer');
    await footerPage.evaluate(() => document.getElementById('tangent-viewport-bottom-style').textContent = '');
    await footerPage.waitForFunction(() => getComputedStyle(document.documentElement).scrollPaddingBottom === '64px');
    console.log('PASS: costly scan deferred until scroll paused, footer clearance repaired after DOM replacement');
  } finally {
    await browser.close();
  }
})().catch(error => {
  console.error(error);
  process.exitCode = 1;
});
