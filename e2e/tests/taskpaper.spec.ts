// TaskPaper outlines (DESIGN, "TaskPaper"; outline.ts, outlinetext.ts,
// commands.ts, the core's outline.rs): a `.taskpaper` file opens styled by
// the core (a project heavier, a note quieter, tags muted, what is done
// faded and struck with everything under it), its tasks' dashes drawn as
// boxes that mark them done with today's date; the outline in the preview,
// followed; an outliner's Enter, Tab with the subtree and moves; done by
// its key; a filter by TaskPaper's queries, typing while filtered, a tag
// clicked; a copy as Markdown. And how a large outline opens, types and
// filters (recorded, not asserted).

import { expect, type Page } from "@playwright/test";

import { editorText, expectOnDisk, hrefOf, pageTest, preview, readDoc, summary, test, writeDoc } from "./helpers";

/** The modifier `secondary` is in this page (keymap.ts says which). */
async function secondary(page: Page): Promise<string> {
  return (await page.locator("html").getAttribute("data-keyboard")) === "apple" ? "Meta" : "Control";
}

async function open(page: Page, name: string, text: string): Promise<void> {
  await page.goto(hrefOf(name));
  await expect.poll(() => editorText(page), { message: "the editor's text" }).toBe(text);
  await expect(page.locator("#status")).toHaveAttribute("data-state", /saved|saving/);
}

/** Opens `name` with markup hidden: its lines drawn (the dashes are
 * boxes, so the text is not read as typed). */
async function openDrawn(page: Page, name: string): Promise<void> {
  await page.goto(hrefOf(name));
  await expect(page.locator(".cm-content .cm-line", { hasText: "vacuum" })).toBeVisible();
  await expect(page.locator("#status")).toHaveAttribute("data-state", /saved|saving/);
}

/** The editor's line that holds `text`. */
const line = (page: Page, text: string) => page.locator(".cm-content .cm-line", { hasText: text });

/** Today's date in the browser, as the page sends it. */
function today(page: Page): Promise<string> {
  return page.evaluate(() => {
    const d = new Date();
    const pad = (n: number) => String(n).padStart(2, "0");
    return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
  });
}

const OUTLINE = [
  "Inbox:",
  "\t- call the plumber @phone",
  "\t- renew passport @due(2020-01-01)",
  "\ta loose note",
  "Home: @weekend",
  "\t- buy milk @done(2026-11-01)",
  "\t\tskimmed",
  "\t- water plants @due(2999-01-01)",
  "\tChores:",
  "\t\t- vacuum",
  "",
].join("\n");

const style = (where: ReturnType<typeof line>, sel: string, prop: string) =>
  where
    .locator(sel)
    .first()
    .evaluate((e, p) => getComputedStyle(e).getPropertyValue(p), prop);

// (in a browser that hides markup, as a new one does: the boxes are drawn)
pageTest("an outline opens styled, its boxes drawn, its outline in the preview", async ({ page }, info) => {
  const name = `t/${info.project.name}-tp/styled.taskpaper`;
  writeDoc(name, OUTLINE);
  await openDrawn(page, name);
  await expect(page.locator("body")).toHaveAttribute("data-kind", "taskpaper");
  // a project heavier; a note quieter than a task; a tag muted, its value
  // slanted
  await expect(line(page, "Inbox:")).toHaveClass(/ps-tp-project/);
  expect(Number(await line(page, "Inbox:").evaluate((e) => getComputedStyle(e).fontWeight))).toBeGreaterThanOrEqual(700);
  const task = await line(page, "call the plumber").locator(".ps-tp-body").evaluate((e) => getComputedStyle(e).color);
  const note = await line(page, "a loose note").evaluate((e) => getComputedStyle(e).color);
  expect(note).not.toBe(task);
  expect(await style(line(page, "renew passport"), ".ps-tp-tag", "color")).toBe(note);
  expect(await style(line(page, "renew passport"), ".ps-tp-tag-value", "font-style")).toBe("italic");
  // done, and everything under it: faded and struck, its tag not struck
  for (const t of ["buy milk", "skimmed"]) {
    await expect(line(page, t)).toHaveClass(/ps-tp-finished/);
    expect(await style(line(page, t), ".ps-tp-body", "text-decoration-line")).toBe("line-through");
  }
  expect(await style(line(page, "buy milk"), ".ps-tp-tag", "text-decoration-line")).toBe("none");
  await expect(line(page, "water plants")).not.toHaveClass(/ps-tp-finished/);
  // the dashes drawn as boxes, the done one ticked; tabs four columns wide
  await expect(page.locator(".cm-content .pd-outline-box")).toHaveCount(5);
  await expect(line(page, "buy milk").locator(".pd-outline-box")).toHaveAttribute("aria-checked", "true");
  await expect(line(page, "vacuum").locator(".pd-outline-box")).toHaveAttribute("aria-checked", "false");
  expect(await page.locator(".cm-content").evaluate((e) => getComputedStyle(e).tabSize)).toBe("4");
  // the preview: projects as headings in sections, tasks with boxes, tags
  const f = preview(page);
  await expect(f.locator("section.project h1", { hasText: "Inbox" })).toBeVisible();
  await expect(f.locator("section.project h2", { hasText: "Chores" })).toBeVisible();
  await expect(f.locator("input[type=checkbox]")).toHaveCount(5);
  await expect(f.locator("span.tag[data-tag-name=phone]")).toHaveText("@phone");
  const struck = await f.locator("li", { hasText: "buy milk" }).evaluate((e) => getComputedStyle(e).textDecorationLine);
  expect(struck).toBe("line-through");
  // it follows typing
  await line(page, "vacuum").click();
  await page.keyboard.press("End");
  await page.keyboard.type(" the stairs");
  await expect(f.locator("li", { hasText: "vacuum the stairs" })).toBeVisible();
  await page.locator("#editor").screenshot({ path: info.outputPath("outline.png") });
});

pageTest("a box ticks and unticks with today's date, and undo undoes it", async ({ page }, info) => {
  const name = `t/${info.project.name}-tp/box.taskpaper`;
  writeDoc(name, OUTLINE);
  await openDrawn(page, name);
  const date = await today(page);
  const box = line(page, "call the plumber").locator(".pd-outline-box");
  await box.click();
  await expectOnDisk(name, OUTLINE.replace("@phone", `@phone @done(${date})`));
  await expect(line(page, "call the plumber").locator(".pd-outline-box")).toHaveAttribute("aria-checked", "true");
  await expect(line(page, "call the plumber")).toHaveClass(/ps-tp-finished/);
  // again: not done
  await line(page, "call the plumber").locator(".pd-outline-box").click();
  await expectOnDisk(name, OUTLINE);
  await expect(line(page, "call the plumber").locator(".pd-outline-box")).toHaveAttribute("aria-checked", "false");
  // ticked, then undone by undo
  await line(page, "vacuum").locator(".pd-outline-box").click();
  await expectOnDisk(name, OUTLINE.replace("- vacuum", `- vacuum @done(${date})`));
  await line(page, "a loose note").click();
  await page.keyboard.press(`${await secondary(page)}+z`);
  await expectOnDisk(name, OUTLINE);
});

test("Enter, Tab with the subtree, moves among siblings, done by its key", async ({ page }, info) => {
  const name = `t/${info.project.name}-tp/keys.taskpaper`;
  writeDoc(name, OUTLINE);
  await open(page, name, OUTLINE);
  const mod = await secondary(page);
  // Enter after a task: the next task, at its level
  await line(page, "water plants").click();
  await page.keyboard.press("End");
  await page.keyboard.press("Enter");
  await page.keyboard.type("new task");
  await expect.poll(() => editorText(page)).toContain("\t- water plants @due(2999-01-01)\n\t- new task\n\tChores:");
  // on an empty task: the list ends, the line stays at its level
  await page.keyboard.press("Enter");
  await page.keyboard.press("Enter");
  await page.keyboard.type("a note");
  await expect.poll(() => editorText(page)).toContain("\t- new task\n\ta note\n\tChores:");
  // after a project: a task one level in
  await line(page, "Chores:").click();
  await page.keyboard.press("End");
  await page.keyboard.press("Enter");
  await page.keyboard.type("dust");
  await expect.poll(() => editorText(page)).toContain("\tChores:\n\t\t- dust\n\t\t- vacuum");
  // Tab: the item and everything under it a level in; Shift-Tab back
  await line(page, "buy milk").click();
  await page.keyboard.press("Tab");
  await expect.poll(() => editorText(page)).toContain("Home: @weekend\n\t\t- buy milk @done(2026-11-01)\n\t\t\tskimmed\n\t- water");
  await page.keyboard.press("Shift+Tab");
  await expect.poll(() => editorText(page)).toContain("Home: @weekend\n\t- buy milk @done(2026-11-01)\n\t\tskimmed\n\t- water");
  // two items selected: both, each with its subtree
  await line(page, "Inbox:").click();
  await page.keyboard.press("Home");
  for (let i = 0; i < 5; i++) await page.keyboard.press("Shift+ArrowDown");
  await page.keyboard.press("Tab");
  await expect.poll(() => editorText(page)).toContain("\tInbox:\n\t\t- call the plumber @phone\n\t\t- renew passport @due(2020-01-01)\n\t\ta loose note\n\tHome: @weekend\n\t\t- buy milk");
  await page.keyboard.press("Shift+Tab");
  await expect.poll(() => editorText(page)).toMatch(/^Inbox:\n\t- call the plumber @phone\n/);
  // moved down past its sibling, with what is under it; and back up
  await line(page, "buy milk").click();
  await page.keyboard.press("Alt+ArrowDown");
  await expect.poll(() => editorText(page)).toContain("Home: @weekend\n\t- water plants @due(2999-01-01)\n\t- buy milk @done(2026-11-01)\n\t\tskimmed\n\t- new task");
  // the cursor went with it: a second move takes it further
  await page.keyboard.press("Alt+ArrowDown");
  await expect.poll(() => editorText(page)).toContain("\t- new task\n\t- buy milk @done(2026-11-01)\n\t\tskimmed\n\ta note");
  await page.keyboard.press("Alt+ArrowUp");
  await page.keyboard.press("Alt+ArrowUp");
  await expect.poll(() => editorText(page)).toContain("Home: @weekend\n\t- buy milk @done(2026-11-01)\n\t\tskimmed\n\t- water plants");
  // done by TaskPaper's key, Command-D (Ctrl-D elsewhere)
  await line(page, "water plants").click();
  await page.keyboard.press(`${mod}+d`);
  const date = await today(page);
  await expect.poll(() => editorText(page)).toContain(`\t- water plants @due(2999-01-01) @done(${date})\n`);
  await expectOnDisk(name, await editorText(page));
});

test("filtered, the cursor stays on the shown lines: End, a click beside a line's text, the arrows", async ({ page }, info) => {
  const name = `t/${info.project.name}-tp/beside.taskpaper`;
  // (an empty line alone hidden, a run between two lines, and one to the end)
  const text = "Inbox:\n\n\t- renew passport @due(2020-01-01)\n\t- call the plumber\n\ta note\n\t- old bill @due(2020-02-02)\nHome:\n\t- vacuum\n";
  writeDoc(name, text);
  await open(page, name, text);
  const mod = await secondary(page);
  await page.locator(".cm-content").click();
  await page.keyboard.press(`${mod}+Alt+f`);
  await page.getByRole("textbox", { name: "Filter the outline by a TaskPaper query" }).fill("@due <[d] today");
  await expect(page.locator(".cm-content .cm-line")).toHaveCount(3);
  const head = () =>
    page.evaluate(() => {
      type View = { state: { selection: { main: { head: number } } } };
      return (document.querySelector(".cm-content") as unknown as { cmTile: { root: { view: View } } }).cmTile.root.view.state.selection.main.head;
    });
  const endOf = (words: string) => text.indexOf("\n", text.indexOf(words));
  const ends = [endOf("Inbox:"), endOf("renew"), endOf("old bill")];
  for (const [i, words] of ["Inbox:", "renew passport", "old bill"].entries()) {
    const l = line(page, words);
    const box = (await l.boundingBox())!;
    await page.mouse.click(box.x + box.width - 5, box.y + box.height / 2);
    await expect.poll(head).toBe(ends[i]);
    await page.keyboard.press("End");
    expect(await head()).toBe(ends[i]);
    await page.keyboard.press("Home");
    await page.keyboard.press("End");
    expect(await head()).toBe(ends[i]);
  }
  // past the last shown line: nowhere; back over a run, and on over it
  await page.keyboard.press("ArrowRight");
  expect(await head()).toBe(ends[2]);
  await line(page, "renew passport").click({ position: { x: 60, y: 8 } });
  await page.keyboard.press("End");
  await page.keyboard.press("ArrowRight");
  expect(await head()).toBe(text.indexOf("\t- old bill"));
  await page.keyboard.press("ArrowLeft");
  expect(await head()).toBe(ends[1]);
  // what is typed after a click beside the last one goes there
  const last = (await line(page, "old bill").boundingBox())!;
  await page.mouse.click(last.x + last.width - 5, last.y + last.height / 2);
  await page.keyboard.type(" now");
  await expectOnDisk(name, text.replace("2020-02-02)", "2020-02-02) now"));
});

test("a filter by a tag, by a date, a bad query, typing while filtered, Escape", async ({ page }, info) => {
  const name = `t/${info.project.name}-tp/filter.taskpaper`;
  writeDoc(name, OUTLINE);
  await open(page, name, OUTLINE);
  const mod = await secondary(page);
  await line(page, "vacuum").click();
  await page.keyboard.press(`${mod}+Alt+f`);
  const field = page.getByRole("textbox", { name: "Filter the outline by a TaskPaper query" });
  await expect(field).toBeFocused();
  // a tag: the item and its project, the project quieter
  await field.fill("@phone");
  await expect.poll(() => editorText(page)).toBe("Inbox:\n\t- call the plumber @phone");
  await expect(line(page, "Inbox:")).toHaveClass(/tp-context/);
  await expect(line(page, "call the plumber")).not.toHaveClass(/tp-context/);
  await expect(page.locator(".tp-filter-count")).toHaveText("1 item");
  // a date: the overdue
  await field.fill("@due <[d] today and not @done");
  await expect.poll(() => editorText(page)).toBe("Inbox:\n\t- renew passport @due(2020-01-01)");
  // a bad query: its words under the field; the filter shown stays
  await field.fill("//task and @done");
  await expect(page.locator(".tp-filter-error")).toHaveText(/^at character 8: expected/);
  expect(await editorText(page)).toBe("Inbox:\n\t- renew passport @due(2020-01-01)");
  await expect(page.locator("#status")).not.toHaveAttribute("data-state", "failed");
  await field.fill("@due <[d] today and not @done");
  await expect(page.locator(".tp-filter-error")).toBeHidden();
  // typing in a shown line: saved, and the line stays shown
  await line(page, "renew passport").click();
  await page.keyboard.press("End");
  await page.keyboard.type(" soon");
  await page.keyboard.press("Enter");
  await page.keyboard.type("book a slot");
  await expectOnDisk(name, OUTLINE.replace("@due(2020-01-01)\n", "@due(2020-01-01) soon\n\t- book a slot\n"));
  // (after the core's next answer too)
  await page.waitForTimeout(600);
  await expect.poll(() => editorText(page)).toBe("Inbox:\n\t- renew passport @due(2020-01-01) soon\n\t- book a slot");
  // a deletion into hidden lines is not made: Delete at the end of a
  // shown line before hidden ones (the editor's own atomic stretch), and
  // a selection of everything deleted (refused, and said)
  await page.keyboard.press("End");
  await page.keyboard.press("Delete");
  await page.keyboard.press(`${mod}+a`);
  await page.keyboard.press("Backspace");
  await expect(page.locator("#notice")).toContainText("lines the filter hides");
  await page.waitForTimeout(300);
  await expectOnDisk(name, OUTLINE.replace("@due(2020-01-01)\n", "@due(2020-01-01) soon\n\t- book a slot\n"));
  expect(await editorText(page)).toBe("Inbox:\n\t- renew passport @due(2020-01-01) soon\n\t- book a slot");
  // Escape: everything again
  await page.keyboard.press("Escape");
  await expect.poll(() => editorText(page)).toContain("\ta loose note\nHome: @weekend");
  await expect(page.locator(".tp-filter")).toHaveCount(0);
  // a tag clicked with the link's gesture: filtered by it
  const tag = line(page, "call the plumber").locator(".ps-tp-tag");
  await tag.click({ modifiers: [mod === "Meta" ? "Meta" : "Control"] });
  await expect(field).toHaveValue("@phone");
  await expect.poll(() => editorText(page)).toBe("Inbox:\n\t- call the plumber @phone");
  // an empty field shows everything
  await field.fill("");
  await expect.poll(() => editorText(page)).toContain("\t\t- vacuum");
});

test("Save a copy as Markdown: a note beside it with the library's text", async ({ page }, info) => {
  const dir = `t/${info.project.name}-tp`;
  const name = `${dir}/copy.taskpaper`;
  writeDoc(name, OUTLINE);
  await open(page, name, OUTLINE);
  const run = async () => {
    await page.keyboard.press("F1");
    const dialog = page.getByRole("dialog", { name: "Run a command" });
    await dialog.getByRole("combobox").fill("save a copy as markdown");
    await expect(dialog.locator("[role=option]")).toHaveCount(1);
    await page.keyboard.press("Enter");
  };
  await line(page, "vacuum").click();
  await run();
  const markdown =
    "# Inbox\n\n- [ ] call the plumber \\@phone\n- [ ] renew passport \\@due(2020-01-01)\n\na loose note\n\n# Home \\@weekend\n\n- [x] buy milk \\@done(2026-11-01)\n\n  skimmed\n\n- [ ] water plants \\@due(2999-01-01)\n\n## Chores\n\n- [ ] vacuum\n";
  await expect(page).toHaveURL(new RegExp(`${encodeURIComponent("copy")}\\.md$`));
  await expect.poll(() => editorText(page)).toBe(markdown);
  await expectOnDisk(`${dir}/copy.md`, markdown);
  await expect(page.locator("body")).toHaveAttribute("data-kind", "markdown");
  // again: never over the first copy
  await page.goto(hrefOf(name));
  await expect.poll(() => editorText(page)).toBe(OUTLINE);
  await line(page, "vacuum").click();
  await run();
  await expectOnDisk(`${dir}/copy 2.md`, markdown);
  expect(readDoc(`${dir}/copy.md`).toString()).toBe(markdown);
});

/** The little of CodeMirror's view a test reaches into. */
type View = {
  state: { selection: { main: { head: number } } };
  dispatch: (t: object) => void;
  contentDOM: HTMLElement;
};

function frameSummary(gaps: number[]): string {
  const sorted = [...gaps].sort((a, b) => a - b);
  return JSON.stringify({ median: Math.round(sorted[Math.floor(sorted.length / 2)]!), p99: Math.round(sorted[Math.floor(sorted.length * 0.99)]!), max: Math.round(sorted.at(-1)!) });
}

test("a large outline opens, types and filters smoothly: 20,000 lines", async ({ page }, info) => {
  test.setTimeout(180_000);
  const name = `t/${info.project.name}-tp-large/big.taskpaper`;
  const lines: string[] = [];
  for (let p = 0; lines.length < 20_000; p++) {
    lines.push(`Project ${p}: @area(a${p % 7})`);
    for (let k = 0; k < 18; k++) lines.push(`\t- task ${p}.${k} @n(${p * 18 + k})${k % 5 === 0 ? " @done(2026-01-01)" : ""}${k % 9 === 0 ? ` @due(2026-${String((k % 12) + 1).padStart(2, "0")}-01)` : ""}`);
    lines.push(`\tnotes of project ${p}`);
  }
  writeDoc(name, lines.join("\n") + "\n");
  const t0 = Date.now();
  await page.goto(hrefOf(name));
  await expect(line(page, "Project 0:").first()).toHaveClass(/ps-tp-project/, { timeout: 30_000 });
  const openMs = Date.now() - t0;
  // keys: from each key to its character drawn; frames between; with the
  // preview open and following, then with the preview hidden
  await line(page, "task 0.4 ").click();
  await page.keyboard.press("End");
  const mod = await secondary(page);
  const typing = async (letters: string) => {
    await page.evaluate(() => {
      const w = window as unknown as { probe: { key: number; times: number[]; want: string }; frames: { last: number; gaps: number[] } };
      w.probe = { key: 0, times: [], want: "" };
      document.addEventListener("keydown", (e) => (w.probe.key = e.timeStamp), true);
      new MutationObserver(() => {
        const p = w.probe;
        if (p.want !== "" && document.querySelector(".cm-content")!.textContent!.includes(p.want)) {
          p.times.push(performance.now() - p.key);
          p.want = "";
        }
      }).observe(document.querySelector(".cm-content")!, { childList: true, subtree: true, characterData: true });
      w.frames = { last: performance.now(), gaps: [] };
      const tick = (t: number) => {
        w.frames.gaps.push(t - w.frames.last);
        w.frames.last = t;
        requestAnimationFrame(tick);
      };
      requestAnimationFrame(tick);
    });
    let typed = " ";
    await page.keyboard.type(" ");
    for (const c of letters) {
      typed += c;
      await page.evaluate((want) => ((window as unknown as { probe: { want: string } }).probe.want = want), typed);
      await page.keyboard.type(c);
      await expect.poll(() => page.evaluate(() => (window as unknown as { probe: { want: string } }).probe.want), { intervals: [10] }).toBe("");
    }
    const keys = await page.evaluate(() => (window as unknown as { probe: { times: number[] } }).probe.times);
    const frames = await page.evaluate(() => (window as unknown as { frames: { gaps: number[] } }).frames.gaps.slice(1));
    return { keys, frames };
  };
  const open1 = await typing("qwertyuiopasdfghjklz");
  // (the preview's key: secondary-shift-v)
  await page.keyboard.press(`${mod}+Shift+v`);
  await expect(page.locator("#preview")).toBeHidden();
  await page.waitForTimeout(500);
  const closed = await typing("mnbvcxzlkjhgfdsapoiu");
  // (the preview's key: secondary-shift-v)
  await page.keyboard.press(`${mod}+Shift+v`);
  await expect(page.locator("#preview")).toBeVisible();
  // a filter: from the query typed to its rows shown
  await page.keyboard.press(`${mod}+Alt+f`);
  const field = page.getByRole("textbox", { name: "Filter the outline by a TaskPaper query" });
  const filters: string[] = [];
  for (const q of ["@n = 7777", "@due <[d] 2026-03-01 and not @done", "project Project 900//*"]) {
    // in the page: from the field's input to the count said and the
    // frame after it drawn (150 ms of it is the pause the filter waits
    // for while a query is typed)
    await page.evaluate(() => {
      const w = window as unknown as { filterTimes: { input: number; shown: number } };
      w.filterTimes = { input: 0, shown: 0 };
      const input = document.querySelector<HTMLInputElement>(".tp-filter input")!;
      input.addEventListener("input", () => (w.filterTimes.input = performance.now()), { once: true });
      const count = document.querySelector(".tp-filter-count")!;
      const seen = new MutationObserver(() => {
        if (/item/.test(count.textContent ?? "")) {
          seen.disconnect();
          requestAnimationFrame(() => (w.filterTimes.shown = performance.now()));
        }
      });
      seen.observe(count, { childList: true, characterData: true, subtree: true });
    });
    await field.fill(q);
    await expect.poll(() => page.evaluate(() => (window as unknown as { filterTimes: { shown: number } }).filterTimes.shown), { timeout: 30_000 }).toBeGreaterThan(0);
    const ms = await page.evaluate(() => {
      const t = (window as unknown as { filterTimes: { input: number; shown: number } }).filterTimes;
      return Math.round(t.shown - t.input);
    });
    filters.push(`${q}: ${ms} ms (${await page.locator(".tp-filter-count").textContent()})`);
  }
  await expect.poll(() => editorText(page)).toContain("Project 900:");
  // typing while filtered, in the large outline
  await line(page, "task 900.3 ").click();
  await page.keyboard.press("End");
  const t2 = Date.now();
  await page.keyboard.type(" x");
  await expect(line(page, "task 900.3 ")).toContainText(" x");
  const filteredKey = Date.now() - t2;
  // Escape: everything shown again, the line typed in where it was on the
  // screen: after the key's frame, and with the
  // key's scroll to the cursor still waiting (Escape in the same task as
  // the key, the order a loaded machine made once)
  const place = (text: string) =>
    page.evaluate((text) => {
      const box = document.querySelector(".cm-scroller")!.getBoundingClientRect();
      const el = [...document.querySelectorAll(".cm-content .cm-line")].find((l) => l.textContent!.includes(text));
      return el === undefined ? null : Math.round(el.getBoundingClientRect().top - box.top);
    }, text);
  const kept = async (text: string, before: number) => {
    await expect.poll(() => editorText(page)).toContain("notes of project 899");
    // (within 2 px: the line's box and the cursor's differ by a pixel)
    const off = async () => Math.abs(((await place(text)) ?? Infinity) - before);
    await expect.poll(off).toBeLessThanOrEqual(2);
    // (and still there a moment later: nothing waiting moves it)
    await page.waitForTimeout(300);
    expect(await off()).toBeLessThanOrEqual(2);
  };
  const before1 = (await place("task 900.3 "))!;
  await page.keyboard.press("Escape");
  await kept("task 900.3 ", before1);
  await page.keyboard.press(`${mod}+Alt+f`);
  await field.fill("project Project 900//*");
  await expect.poll(() => editorText(page)).not.toContain("notes of project 899");
  await line(page, "task 900.4 ").click();
  await page.keyboard.press("End");
  const before2 = (await place("task 900.4 "))!;
  await page.evaluate(() => {
    const view = (document.querySelector(".cm-content") as unknown as { cmTile: { root: { view: View } } }).cmTile.root.view;
    const at = view.state.selection.main.head;
    view.dispatch({ changes: { from: at, insert: "y" }, selection: { anchor: at + 1 }, userEvent: "input.type", scrollIntoView: true });
    view.contentDOM.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", code: "Escape", keyCode: 27, bubbles: true, cancelable: true }));
  });
  await kept("task 900.4 ", before2);
  info.annotations.push({ type: "20,000 lines: from the address to its first line styled, ms", description: String(openMs) });
  info.annotations.push({ type: "20,000 lines: a key to its character drawn, ms (preview open)", description: summary(open1.keys) });
  info.annotations.push({ type: "20,000 lines: frames while typing, ms between them (preview open)", description: frameSummary(open1.frames) });
  info.annotations.push({ type: "20,000 lines: a key to its character drawn, ms (preview hidden)", description: summary(closed.keys) });
  info.annotations.push({ type: "20,000 lines: frames while typing, ms between them (preview hidden)", description: frameSummary(closed.frames) });
  info.annotations.push({ type: "20,000 lines: a filter typed to its rows shown", description: filters.join("; ") });
  info.annotations.push({ type: "20,000 lines: two keys typed while filtered, to drawn, ms", description: String(filteredKey) });
});
