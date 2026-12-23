// The pictures of README.md and the manual (scripts/pictures), taken of a
// copy of the manual itself, in the Playwright container.
import { chromium } from "@playwright/test";

const [url, out] = [process.env.PANDA_URL, process.env.PANDA_PICTURES];
const browser = await chromium.launch();

async function shot(name, options, act) {
  const context = await browser.newContext({ bypassCSP: true, deviceScaleFactor: 2, colorScheme: "light", ...options });
  const page = await context.newPage();
  page.setDefaultTimeout(10_000);
  await page.goto(`${url}/#${encodeURIComponent("tour.md")}`);
  await page.locator(".cm-line").first().waitFor();
  // (Chromium's `system-ui` is no font of the container's)
  await page.addStyleTag({ content: ':root { --ui-font: "Red Hat Text", sans-serif !important; }' });
  await act(page);
  await page.evaluate(() => document.fonts.ready);
  await page.waitForTimeout(1500);
  await page.screenshot({ path: `${out}/${name}.png` });
  await context.close();
  console.log(name);
}

const wide = { viewport: { width: 1280, height: 800 } };
/** The line that holds `words` brought to the top of the text. */
const top = (page, words) =>
  page.evaluate(async (words) => {
    const scroller = document.querySelector("#editor .cm-scroller");
    for (let y = 0; y < scroller.scrollHeight; y += 200) {
      const line = [...document.querySelectorAll("#editor .cm-line")].find((l) => l.textContent.includes(words));
      if (line) {
        scroller.scrollTop += line.getBoundingClientRect().top - scroller.getBoundingClientRect().top - 12;
        return;
      }
      scroller.scrollTop = y;
      await new Promise((r) => setTimeout(r, 80));
    }
    throw new Error(`no line with ${words}`);
  }, words);

await shot("panda", wide, (page) => top(page, "Things to do"));
await shot("table", wide, async (page) => {
  await top(page, "A table");
  await page.locator(".cm-line", { hasText: "| Black bamboo" }).click();
  await page.keyboard.press("Control+Alt+Enter");
  await page.locator("[role=grid]").first().waitFor();
});
await shot("phone", { viewport: { width: 390, height: 780 }, hasTouch: true }, async (page) => {
  await page.locator('#panes [data-pane="preview"]').click();
});
await shot("site", wide, async (page) => {
  await page.locator("#site-toggle").click();
  await page.frameLocator("#site-frame").locator("h1").first().waitFor({ timeout: 150_000 });
});
await browser.close();
