// The soak: the promise "no data loss" under failures drawn at random, for
// as long as one likes (DESIGN, "Testing and the loop"). A person types
// known, unique words (`sk000123z`: each carries a counter) into a few
// notes through the real page, at a brisk pace, while a seeded generator
// draws what goes wrong: the connection closed, refused, blocked (nothing
// passes, nothing is refused), deaf one way, stalled; the server killed
// (SIGKILL) and started again on its port; another folder served at the
// address for a while, then the first again; the page reloaded, hidden and
// shown again; a note changed on disk by another program; another note
// opened; with tabs (DESIGN, "Tabs inside one page"), a note opened in a
// new tab, another tab shown, the tab shown closed (its typing perhaps not
// yet confirmed), and so a reload with several tabs open; a note clicked
// in the files (in the temporary tab, which a click reuses: the note
// typed in last is kept open, the typing and the click perhaps close
// together), and every tab closed (the window empty until a note is
// opened again: the typist waits); typing at several cursors at once
// (DESIGN, "Several cursors"), which makes one change of several ranges,
// its text no counted word. At the end, everything lifted and the page settled, the files on
// disk must hold every word typed exactly once, in the note it was typed
// in (in order, where no merge came between), or a second file (a conflict
// copy, a note of kept typing) or a notice the person was shown must
// account for it; nothing is doubled, and nothing goes to the other
// folder.
//
// `SOAK_SEED` and `SOAK_SECONDS` (scripts/soak passes them through
// scripts/e2e) give the run; the same seed draws the same events in the
// same order, a typed word's spelling and pauses included, but their
// moments, so what they interrupt, differ from run to run. `SOAK_ENGINES`
// says which engines run it (WebKit by default): scripts/e2e starts a
// server for each (PANDA_SOAK/ENGINE: its folder `library`, the other
// folder `other`, and the control files of its supervisor).

import * as fs from "node:fs";
import * as path from "node:path";

import { expect, type Page } from "@playwright/test";

import { hrefOf, pageTest as test } from "./helpers";
import { type Deaf, relay } from "./relay";

const root = process.env.PANDA_SOAK ?? "";
const engines = (process.env.SOAK_ENGINES || "webkit").split(/[\s,]+/).filter((e) => e !== "");
const SEED = Number(process.env.SOAK_SEED || "1");
const SECONDS = Number(process.env.SOAK_SECONDS || "60");

/** A small seeded generator (mulberry32): the same seed, the same draws. */
function generator(seed: number): () => number {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

const NOTES = ["soak/one.md", "soak/two.md", "soak/three.md"];
const WORD = /sk(\d{6})z/g;
const word = (n: number) => `sk${String(n).padStart(6, "0")}z`;

type Folder = "library" | "other";
type NetState = Deaf | "pass" | "refuse" | "stall";

interface Typed {
  n: number;
  /** When it was typed, in ms from the start. */
  t: number;
  /** Where the page showed it: the folder (the library's name) and the note. */
  folder: string;
  note: string;
  /** typed: seen in the editor's line after it was typed; unseen: not
   * there (the page was elsewhere), so not counted. */
  seen: boolean;
  why?: string;
}

interface Event {
  t: number;
  kind: string;
  detail?: string;
}

/** The server's supervisor (scripts/e2e): kills it, or chooses the folder
 * the next start serves. */
class Supervisor {
  constructor(private readonly dir: string) {}
  async kill(): Promise<void> {
    const kill = path.join(this.dir, "control", "kill");
    fs.writeFileSync(kill, "");
    await expect.poll(() => fs.existsSync(kill), { timeout: 10_000 }).toBe(false);
  }
  async serve(folder: Folder): Promise<void> {
    fs.writeFileSync(path.join(this.dir, "control", "folder"), folder === "other" ? "other\n" : "library\n");
    await this.kill();
  }
}

/** Every file of a folder (its `.panda` left out), relative path to text. */
function filesOf(dir: string): Map<string, string> {
  const out = new Map<string, string>();
  const walk = (d: string) => {
    for (const e of fs.readdirSync(path.join(dir, d), { withFileTypes: true })) {
      const rel = d === "" ? e.name : `${d}/${e.name}`;
      if (e.isDirectory()) {
        if (e.name !== ".panda") walk(rel);
      } else if (e.isFile()) out.set(rel, fs.readFileSync(path.join(dir, rel), "utf8"));
    }
  };
  walk("");
  return out;
}

/** Another program changes a note: a line appended, a line put after the
 * heading, or the heading changed; written whole and renamed over the
 * file, as editors do, unless the file changed meanwhile (then tried
 * again). Returns what it did. */
function changeOnDisk(file: string, how: number, marker: string): string {
  if (how === 0) {
    fs.appendFileSync(file, `\nexternal ${marker}\n`);
    return "appended a line";
  }
  for (let i = 0; i < 20; i++) {
    const before = fs.readFileSync(file, "utf8");
    const lines = before.split("\n");
    if (how === 1) lines.splice(1, 0, "", `inserted ${marker}`);
    else lines[0] = `${lines[0]} ${marker}`;
    const tmp = `${path.dirname(file)}/.soak-${marker}.tmp`;
    fs.writeFileSync(tmp, lines.join("\n"));
    if (fs.readFileSync(file, "utf8") === before) {
      fs.renameSync(tmp, file);
      return how === 1 ? "put a line after the heading" : "changed the heading";
    }
    fs.unlinkSync(tmp);
  }
  return "gave up (the file kept changing)";
}

for (const engine of ["webkit", "chromium", "firefox"]) {
  test(`soak in ${engine}: no word typed is lost or doubled, whatever fails`, async ({ page }, info) => {
    test.skip(info.project.name !== engine, "its own engine's project");
    test.skip(root === "" || !engines.includes(engine), `run by scripts/e2e with SOAK_ENGINES naming ${engine}`);
    test.setTimeout((SECONDS + 300) * 1000);
    const dir = path.join(root, engine);
    const url = fs.readFileSync(path.join(dir, "url"), "utf8").trim();
    const supervisor = new Supervisor(dir);
    const folders: Record<Folder, string> = { library: path.join(dir, "library"), other: path.join(dir, "other") };
    for (const [i, note] of NOTES.entries()) {
      for (const f of ["library", "other"] as const) {
        fs.mkdirSync(path.dirname(path.join(folders[f], note)), { recursive: true });
        fs.writeFileSync(path.join(folders[f], note), f === "library" ? `# Note ${i + 1}\n\nStart.\n` : `# The other folder's note ${i + 1}\n`);
      }
    }

    const start = Date.now();
    const now = () => Date.now() - start;
    const events: Event[] = [];
    const log = (kind: string, detail?: string) => events.push({ t: now(), kind, detail });
    /** What the page showed the person: notices and alerts, with times. */
    const shown: Event[] = [];
    await page.exposeBinding("soakSaw", (_source, kind: string, text: string) => {
      if (text !== "") shown.push({ t: now(), kind, detail: text });
    });
    await page.addInitScript(() => {
      const w = window as unknown as { soakSaw: (k: string, t: string) => void };
      // what the tab kept for this page (main.ts takes it as it loads)
      try {
        const held = sessionStorage.getItem("panda:kept");
        if (held !== null) {
          const list = JSON.parse(held) as { name: string; path: string; version: number; updates: unknown[]; client: string }[];
          const said = list.map((k) => `${k.name}/${k.path} from version ${k.version}, ${k.updates.length} updates of ${k.client}`);
          void w.soakSaw("kept", said.join("; "));
        }
      } catch {
        // no storage
      }
      document.addEventListener("DOMContentLoaded", () => {
        for (const id of ["notice", "alert"]) {
          const e = document.getElementById(id);
          if (e === null) continue;
          new MutationObserver(() => {
            if (!e.hidden) void w.soakSaw(id, e.textContent?.trim() ?? "");
          }).observe(e, { childList: true, subtree: true, characterData: true, attributes: true });
        }
        // the connection's state, when it is not Saved or Saving
        const line = document.getElementById("status");
        let was = "";
        if (line !== null) {
          new MutationObserver(() => {
            const s = line.dataset["state"] ?? "";
            const now = s === "saved" || s === "saving" || s === "idle" ? "ok" : s;
            if (now !== was) void w.soakSaw("status", now === "ok" ? "connected" : now);
            was = now;
          }).observe(line, { attributes: true, attributeFilter: ["data-state"] });
        }
        const library = document.getElementById("library");
        if (library !== null) {
          new MutationObserver(() => void w.soakSaw("folder", library.title)).observe(library, { attributes: true, attributeFilter: ["title"] });
        }
      });
    });
    let navigations = 0;
    page.on("framenavigated", (f) => {
      if (f === page.mainFrame()) navigations++;
    });
    const net = await relay(page);

    // ---- the person: types words at the end of the note shown ----
    const typed: Typed[] = [];
    const keys = generator(SEED * 2 + 1);
    let counter = 0;
    let paused = 0;
    let stop = false;
    let busy: Promise<void> = Promise.resolve();
    /** Whether the cursor must be put at the end before the next word. */
    let toEnd = true;
    /** The page is hidden (a phone in a pocket): no typing. */
    let hidden = false;

    const editorShown = async () => {
      try {
        return await page.locator(".cm-content").isVisible();
      } catch {
        return false;
      }
    };
    const typeWord = async () => {
      if (toEnd) {
        await page.locator(".cm-content").focus({ timeout: 5000 });
        await page.keyboard.press("Control+End");
        toEnd = false;
      }
      const n = ++counter;
      const delay = 15 + Math.floor(keys() * 45);
      const fancy = keys() < 0.1;
      const sep = keys() < 0.12 ? "Enter" : " ";
      const t = now();
      const before = navigations;
      await page.keyboard.type(word(n) + (fancy ? "é😀" : ""), { delay });
      let seen = false;
      let folder = "";
      let note = "";
      let why = "";
      try {
        const at = await page.evaluate(() => {
          const sel = window.getSelection();
          const node = sel?.focusNode ?? null;
          const el = node === null ? null : node.nodeType === 1 ? (node as Element) : node.parentElement;
          return {
            line: el?.closest(".cm-line")?.textContent ?? "",
            title: document.title,
            library: document.getElementById("library")?.title ?? "",
          };
        });
        folder = at.library.replace(/^The library: /, "");
        note = at.title.replace(/ · Panda$/, "");
        seen = at.line.includes(word(n)) && navigations === before;
        if (!seen) why = navigations !== before ? "the page was loaded again while it was typed" : "not in the cursor's line";
      } catch (e) {
        why = `the page was loaded again while it was typed (${String(e).split("\n")[0]})`;
      }
      typed.push({ n, t, folder, note, seen, why });
      if (!seen) toEnd = true;
      await page.keyboard.press(sep === "Enter" ? "Enter" : "Space", { delay });
      await page.waitForTimeout(Math.floor(keys() * 250));
    };
    const typist = (async () => {
      while (!stop) {
        if (paused > 0 || hidden || !(await editorShown())) {
          await page.waitForTimeout(100);
          continue;
        }
        const one = typeWord().catch(() => {
          toEnd = true;
        });
        busy = one;
        await one;
      }
    })();
    /** Stops typing after the word being typed, runs `f`, types again. */
    const withoutTyping = async (f: () => Promise<void>) => {
      paused++;
      await busy;
      try {
        await f();
      } finally {
        toEnd = true;
        paused--;
      }
    };

    // ---- the world: failures drawn from the seed ----
    const draw = generator(SEED);
    let netState: NetState = "pass";
    let served: Folder = "library";
    let markers = 0;
    let noteShown = 0;
    const setVisible = (visible: boolean) =>
      page
        .evaluate((v) => {
          if (v) delete (document as unknown as { visibilityState?: string }).visibilityState;
          else Object.defineProperty(document, "visibilityState", { configurable: true, get: () => "hidden" });
          document.dispatchEvent(new Event("visibilitychange"));
        }, visible)
        .catch(() => {});
    /** Loads the page again until it is the page (the server may be down
     * for a moment: a person reloads again). */
    const reload = async () => {
      for (let i = 0; i < 30; i++) {
        try {
          await page.reload({ timeout: 10_000 });
          if ((await page.locator("#editor").count()) > 0) return;
        } catch {
          // the server was down: again
        }
        await page.waitForTimeout(300);
      }
    };
    const setNet = async (next: NetState) => {
      if (netState === "stall") net.unstall();
      if (netState !== "pass" && netState !== "refuse" && netState !== "stall" && next === "pass") {
        // the dead connections reset by the network, or left dead for the
        // page to give up
        if (draw() < 0.5) {
          await net.kill().catch(() => {});
          log("net", "the dead connections closed");
        }
      }
      net.state.block = next === "refuse";
      net.state.deaf = next === "up" || next === "down" || next === "both" ? next : "none";
      if (next === "refuse") await net.kill().catch(() => {});
      if (next === "up" || next === "down" || next === "both") net.deafen(next);
      if (next === "stall") net.stall();
      netState = next;
    };
    const NET_NAMES: Record<string, string> = {
      pass: "the network back",
      refuse: "connections refused",
      both: "blocked: nothing passes, nothing refused",
      up: "deaf up: the page's messages lost",
      down: "deaf down: the server's messages lost",
      stall: "stalled: messages held",
    };
    const kinds: [string, number][] = [
      ["net pass", 4],
      ["net refuse", 1],
      ["net both", 1.5],
      ["net up", 1],
      ["net down", 1],
      ["net stall", 1],
      ["close", 2],
      ["kill", 2],
      ["swap", 1],
      ["reload", 1.5],
      ["visibility", 1.5],
      ["disk", 2.5],
      ["switch", 1.5],
      ["tab new", 1.5],
      ["tab show", 1.5],
      ["tab close", 0.75],
      ["tab click", 1.5],
      ["tab none", 0.25],
      ["cursors", 1.5],
    ];
    // (SOAK_WITHOUT=reload,swap leaves kinds out: to tell findings apart)
    for (const k of (process.env.SOAK_WITHOUT ?? "").split(",")) {
      for (const kind of kinds) if (k !== "" && kind[0].startsWith(k)) kind[1] = 0;
    }
    const total = kinds.reduce((a, [, w]) => a + w, 0);
    const pick = () => {
      let x = draw() * total;
      for (const [k, w] of kinds) {
        x -= w;
        if (x < 0) return k;
      }
      return kinds[kinds.length - 1]![0];
    };

    /** Runs a command of the command list by its name (as a person does:
     * F1, its name, Enter); false when the list was not there (the page
     * loading again, say). */
    const command = async (name: string): Promise<boolean> => {
      try {
        await page.keyboard.press("F1");
        await page.locator("#quick-input").fill(name, { timeout: 5000 });
        await page.locator(`#quick-list [role=option][data-path="${name}"]`).waitFor({ timeout: 5000 });
        await page.keyboard.press("Enter");
        return true;
      } catch {
        await page.keyboard.press("Escape").catch(() => {});
        return false;
      }
    };
    /** Opens `note` in a new tab from quick open (Ctrl-Enter: the
     * container's keyboard is not an Apple one), when it is listed. */
    const inNewTab = async (note: string): Promise<string> => {
      try {
        await page.keyboard.press("Control+p");
        await page.locator("#quick-input").fill(note, { timeout: 5000 });
        const first = page.locator("#quick-list [role=option]").first();
        await first.waitFor({ timeout: 5000 });
        if ((await first.getAttribute("data-path")) !== note) {
          await page.keyboard.press("Escape");
          return "not listed (the list not there yet)";
        }
        await page.keyboard.press("Control+Enter");
        return "asked for";
      } catch (e) {
        await page.keyboard.press("Escape").catch(() => {});
        return `not asked for (${String(e).split("\n")[0]})`;
      }
    };

    await page.goto(new URL(hrefOf(NOTES[0]!), url).href);
    await expect(page.locator(".cm-content")).toBeVisible();
    log("start", `seed ${SEED}, ${SECONDS} s, ${engine}`);
    while (now() < SECONDS * 1000) {
      await page.waitForTimeout(300 + Math.floor(draw() * 3700));
      const kind = pick();
      if (kind.startsWith("net ")) {
        const next = kind.slice(4) as NetState;
        if (next === netState) continue;
        await setNet(next);
        log("net", NET_NAMES[next]);
      } else if (kind === "close") {
        await net.kill().catch(() => {});
        log("close", "the connections closed by the network");
      } else if (kind === "kill") {
        await supervisor.kill();
        log("kill", `the server killed (serving ${served}), started again`);
      } else if (kind === "swap") {
        served = served === "library" ? "other" : "library";
        await supervisor.serve(served);
        log("swap", `the address serves ${served === "other" ? "the other folder" : "the first folder again"}`);
      } else if (kind === "reload") {
        await withoutTyping(async () => {
          log("reload", "the page loaded again");
          await reload();
          hidden = false;
        });
      } else if (kind === "visibility") {
        hidden = !hidden;
        if (hidden) {
          await busy;
          await setVisible(false);
          log("hide", "the page hidden (typing stops)");
        } else {
          await setVisible(true);
          toEnd = true;
          log("show", "the page shown again");
        }
      } else if (kind === "disk") {
        const note = NOTES[Math.floor(draw() * NOTES.length)]!;
        const how = Math.floor(draw() * 3);
        const marker = `ext${String(++markers).padStart(4, "0")}x`;
        const did = changeOnDisk(path.join(folders.library, note), how, marker);
        log("disk", `${note} in the first folder: ${did} (${marker})`);
      } else if (kind === "switch") {
        noteShown = (noteShown + 1 + Math.floor(draw() * (NOTES.length - 1))) % NOTES.length;
        const note = NOTES[noteShown]!;
        if (hidden) {
          log("switch", `${note} not opened: the page is hidden`);
          continue;
        }
        await withoutTyping(async () => {
          log("switch", `${note} opened`);
          await page.evaluate((h) => (location.hash = h), hrefOf(note).slice(1)).catch(() => {});
          // (offline, it opens when the connection is back: typing goes on
          // in the note shown)
          await page.waitForTimeout(300);
        });
      } else if (kind === "cursors") {
        if (hidden) {
          log("cursors", "not done: the page is hidden");
          continue;
        }
        await withoutTyping(async () => {
          // cursors at the beginning of the last lines and at the end (no
          // counted word is cut), then typing at all of them, then one
          // cursor again
          const n = await page
            .evaluate(() => {
              type View = {
                dispatch: (spec: unknown) => void;
                focus: () => void;
                state: {
                  doc: { lines: number; length: number; line: (n: number) => { from: number } };
                  selection: { constructor: { create: (r: unknown[], main: number) => unknown; cursor: (p: number) => unknown } };
                };
              };
              const content = document.querySelector(".cm-content") as unknown as { cmTile?: { root?: { view?: View } } } | null;
              const view = content?.cmTile?.root?.view;
              if (view === undefined) return 0;
              const { doc } = view.state;
              const S = view.state.selection.constructor;
              const at = [...new Set([doc.lines - 2, doc.lines - 1].filter((l) => l >= 1).map((l) => doc.line(l).from).concat(doc.length))];
              view.focus();
              view.dispatch({ selection: S.create(at.map((p) => S.cursor(p)), at.length - 1), userEvent: "select" });
              return at.length;
            })
            .catch(() => 0);
          if (n === 0) {
            log("cursors", "not done: no editor");
            return;
          }
          await page.keyboard.type("mc ", { delay: 20 }).catch(() => {});
          await page.keyboard.press("Escape").catch(() => {});
          log("cursors", `"mc " typed at ${n} cursors`);
        });
      } else if (kind.startsWith("tab ")) {
        const what = kind.slice(4);
        const note = NOTES[Math.floor(draw() * NOTES.length)]!;
        if (hidden) {
          log(kind, "not done: the page is hidden");
          continue;
        }
        if (what === "click") {
          // a plain click in the files, while the typist types on (the
          // temporary tab reused; a key and a click may come together)
          const rowOf = page.locator(`#tree [role="treeitem"][data-path="${note}"] > .row`);
          const done = await rowOf
            .click({ timeout: 3000 })
            .then(() => "clicked")
            .catch((e: unknown) => `not clicked (${String(e).split("\n")[0]})`);
          toEnd = true;
          log(kind, `${note} clicked in the files: ${done}`);
          continue;
        }
        await withoutTyping(async () => {
          if (what === "new") log(kind, `${note} in a new tab: ${await inNewTab(note)}`);
          else if (what === "none") {
            // every tab closed, one after another: the window empty
            let n = 0;
            for (; n < 20 && (await page.title().catch(() => "Panda")) !== "Panda"; n++) {
              if (!(await command("tab.close"))) break;
              await page.waitForTimeout(100);
            }
            log(kind, `every tab closed (${n} closed)${(await page.title().catch(() => "?")) === "Panda" ? "" : ": not all"}`);
          }
          else {
            const name = what === "show" ? (draw() < 0.5 ? "tab.next" : "tab.previous") : "tab.close";
            const shown = await page.title().catch(() => "?");
            const ran = await command(name);
            log(kind, `${name} from ${shown.replace(/ · Panda$/, "")}${ran ? "" : ": the command list was not there"}`);
          }
          await page.waitForTimeout(300);
        });
      }
    }

    // ---- the end: everything lifted, the page settles by itself ----
    stop = true;
    await typist;
    if (hidden) {
      await setVisible(true);
      hidden = false;
    }
    if (netState !== "pass") await setNet("pass");
    if (served !== "library") {
      // What the other folder's server acknowledged is in its history's
      // journal, and in its file 300 ms later; killed before that, it
      // stays in the journal until that folder is served again (rule 3),
      // which the end may never do, and the files are what is read (seed
      // 101: the last words, held by a stall, acknowledged as it was
      // lifted, the server killed at once). So its page settles first.
      const until = Date.now() + 20_000;
      let since = 0;
      while (Date.now() < until) {
        // (idle: every tab closed)
        const saved = await page.evaluate(() => /^(saved|idle)$/.test(document.getElementById("status")?.dataset["state"] ?? "")).catch(() => false);
        if (!saved) since = 0;
        else if (since === 0) since = Date.now();
        else if (Date.now() - since > 1000) break;
        await page.waitForTimeout(200);
      }
      served = "library";
      await supervisor.serve("library");
    }
    log("end", "everything lifted");
    const settled = async (seconds: number) => {
      let since = 0;
      const until = Date.now() + seconds * 1000;
      while (Date.now() < until) {
        const ok = await page
          .evaluate(() => {
            const s = document.getElementById("status")?.dataset["state"];
            return (s === "saved" || s === "idle") && document.getElementById("alert")?.hidden === true;
          })
          .catch(() => false);
        if (!ok) since = 0;
        else if (since === 0) since = Date.now();
        else if (Date.now() - since > 2000) return true;
        await page.waitForTimeout(200);
      }
      const state = await page
        .evaluate(() => ({
          status: document.getElementById("status")?.dataset["state"],
          title: document.title,
          editors: document.querySelectorAll(".cm-editor").length,
          // (looked at again: whether only the showing was stale)
          again: (() => {
            window.dispatchEvent(new Event("online"));
            return document.getElementById("status")?.dataset["state"];
          })(),
          // (CodeMirror's view, found through its content's tile, and the
          // collaboration's version and unconfirmed updates in its state:
          // CodeMirror's internals, for this diagnosis only)
          editor: (() => {
            type View = { state: { values: unknown[]; doc: { toString(): string } } };
            const content = document.querySelector(".cm-content") as unknown as { cmTile?: { root?: { view?: View } } } | null;
            const view = content?.cmTile?.root?.view;
            if (view === undefined) return null;
            const collab = view.state.values.find(
              (x): x is { version: number; unconfirmed: unknown[] } => typeof x === "object" && x !== null && "unconfirmed" in x,
            );
            const words = [...view.state.doc.toString().matchAll(/sk(\d{6})z/g)].map((m) => Number(m[1]));
            return { version: collab?.version, unconfirmed: collab?.unconfirmed.length, words: words.length, first: words.slice(0, 40) };
          })(),
          // (what the page holds unsent: it writes it down when hidden)
          kept: (() => {
            Object.defineProperty(document, "visibilityState", { configurable: true, get: () => "hidden" });
            document.dispatchEvent(new Event("visibilitychange"));
            let held: string | null = "?";
            try {
              held = sessionStorage.getItem("panda:kept");
            } catch {
              // no storage
            }
            delete (document as unknown as { visibilityState?: string }).visibilityState;
            document.dispatchEvent(new Event("visibilitychange"));
            return held;
          })(),
        }))
        .catch((e) => String(e));
      const onDisk = Object.fromEntries(
        (["library", "other"] as const).map((f) => {
          const n = [...fs.readFileSync(path.join(folders[f], NOTES[0]!), "utf8").matchAll(WORD)].map((m) => Number(m[1]));
          return [f, { words: n.length, first: n.slice(0, 40) }];
        }),
      );
      // the core's own view of the note shown: another page asks it
      const note = typeof state === "object" ? state.title.replace(/ · Panda$/, "") : NOTES[0]!;
      const probe = await page.context().newPage();
      const core = await probe
        .goto(new URL("/healthz", url).href)
        .then(() =>
          probe.evaluate(async (note) => {
            const ws = new WebSocket(`ws://${location.host}/ws`);
            const heard: string[] = [];
            ws.onmessage = (m) => {
              const s = String(m.data);
              if (!/"t":"(rendered|styled|files)"/.test(s)) heard.push(s.slice(0, 200));
            };
            await new Promise((r) => (ws.onopen = r));
            ws.send(JSON.stringify({ t: "hello", id: 1, protocol: 0, client: "probe" }));
            ws.send(JSON.stringify({ t: "open", id: 2, path: note }));
            await new Promise((r) => setTimeout(r, 1500));
            ws.close();
            return heard.filter((h) => !h.includes('"id":1')).map((h) => h.replace(/"text":"[^"]*"/, '"text":…'));
          }, note),
        )
        .catch((e) => [String(e)]);
      await probe.close();
      log("not settled yet", `${JSON.stringify(state).slice(0, 3000)} on disk, ${NOTES[0]}: ${JSON.stringify(onDisk)}; the core: ${core.join(" ")}`);
      return false;
    };
    let calm = await settled(60);
    // The page may hold typing of the folder not served: in its alert
    // (typed as a page of it; the alert names the folder served) or kept
    // across a reload (its notice names the folder). That folder served,
    // it is sent; then the first again, for what it may hold of that.
    let after = -1;
    for (let round = 0; round < 3; round++) {
      const alert = (await page.locator("#alert").textContent().catch(() => "")) ?? "";
      // (the notice may have been replaced since: the last one that said
      // so, since the last swap of these; or the one shown now, which
      // stays while the page holds that typing: seed 104, typing of both
      // folders held at once, the other's said before the first swap)
      const showing = (await page.locator("#notice").textContent().catch(() => "")) ?? "";
      const notice = /This tab holds typing that never reached/.test(showing)
        ? showing
        : ([...shown].reverse().find((e) => e.t > after && /This tab holds typing that never reached/.test(e.detail ?? ""))?.detail ?? "");
      after = now();
      let theirs: Folder | null = null;
      if (!calm && alert.includes("now serves another folder")) theirs = alert.includes("(other)") ? "library" : "other";
      else if (/This tab holds typing that never reached/.test(notice)) theirs = notice.includes("in the folder other") ? "other" : "library";
      if (theirs === null) break;
      if (theirs !== served) {
        log("swap", `the address serves ${theirs === "other" ? "the other folder" : "the first folder"}, whose typing the page holds`);
        served = theirs;
        await supervisor.serve(theirs);
        // (a page holding nothing of its own loads itself again on it)
        await page.waitForTimeout(3000);
        calm = await settled(60);
      }
      if (served !== "library") {
        log("swap", "the address serves the first folder again");
        served = "library";
        await supervisor.serve("library");
        await page.waitForTimeout(3000);
        calm = await settled(60);
      }
      if (theirs === "library" && served === "library") break;
    }
    // (the net under the status line, main.ts: how often "Saving…" was
    // shown with everything saved, and put right by it; not a loss, said
    // here so that the defect behind it stays in sight)
    const stale = await page.evaluate(() => document.documentElement.dataset["staleStatus"] ?? "0").catch(() => "?");
    if (stale !== "0") log("stale status", `Saving… shown with all saved, put right by the net ${stale} time(s) since the page was last loaded`);
    log(calm ? "settled" : "not settled", calm ? "" : `the status: ${await page.locator("#status").getAttribute("data-state").catch(() => "?")}`);

    // ---- the property ----
    const disk: Record<string, Map<string, string>> = { library: filesOf(folders.library), other: filesOf(folders.other) };
    /** Where each word is: folder, file, offset. */
    const found = new Map<number, { folder: string; file: string; at: number }[]>();
    for (const [f, files] of Object.entries(disk)) {
      for (const [file, text] of files) {
        for (const m of text.matchAll(WORD)) {
          const n = Number(m[1]);
          const list = found.get(n) ?? [];
          list.push({ folder: f, file, at: m.index });
          found.set(n, list);
        }
      }
    }
    const isCopyOf = (file: string, note: string) => {
      const stem = note.replace(/\.md$/, "");
      return file.startsWith(`${stem} (`) && /\((conflict|typed after its removal)/.test(file);
    };
    const problems: string[] = [];
    const accounted: string[] = [];
    const counted = typed.filter((w) => w.seen);
    for (const w of counted) {
      const where = found.get(w.n) ?? [];
      const inNote = where.filter((x) => x.folder === w.folder && x.file === w.note);
      const copies = where.filter((x) => x.folder === w.folder && isCopyOf(x.file, w.note));
      const elsewhere = where.filter((x) => !inNote.includes(x) && !copies.includes(x));
      const at = `${word(w.n)} (typed at +${(w.t / 1000).toFixed(3)} s in ${w.folder}/${w.note})`;
      if (inNote.length > 1) problems.push(`doubled: ${at}, ${inNote.length} times in its note`);
      if (elsewhere.length > 0) problems.push(`out of place: ${at}, found in ${elsewhere.map((x) => `${x.folder}/${x.file}`).join(", ")}`);
      if (inNote.length === 0) {
        const told = shown.find((e) => e.t > w.t && /could not be merged|is lost|could not be sent/.test(e.detail ?? ""));
        if (copies.length > 0) accounted.push(`${at}: not in its note, kept in ${copies.map((x) => x.file).join(", ")}`);
        else if (told !== undefined) accounted.push(`${at}: not in its note; the page said at +${(told.t / 1000).toFixed(3)} s: ${told.detail}`);
        else problems.push(`missing: ${at}`);
      }
    }
    // a word nobody typed where it is (out of place covers the others)
    for (const [n, where] of found) {
      if (!typed.some((w) => w.n === n)) problems.push(`from nowhere: ${word(n)} in ${where.map((x) => `${x.folder}/${x.file}`).join(", ")}`);
    }
    // the order, in each note, of the words typed there
    const merges = events.filter((e) => e.kind === "disk");
    for (const f of ["library", "other"]) {
      for (const note of NOTES) {
        const mine = counted.filter((w) => w.folder === f && w.note === note);
        for (let i = 1; i < mine.length; i++) {
          const a = mine[i - 1]!;
          const b = mine[i]!;
          const pa = found.get(a.n)?.find((x) => x.folder === f && x.file === note)?.at;
          const pb = found.get(b.n)?.find((x) => x.folder === f && x.file === note)?.at;
          if (pa === undefined || pb === undefined || pa < pb) continue;
          const merged = merges.some((e) => e.t >= a.t - 5000 && e.t <= b.t + 1000 && e.detail?.startsWith(note));
          const what = `${word(a.n)} after ${word(b.n)} in ${f}/${note}`;
          if (merged) accounted.push(`reordered by a merge: ${what}`);
          else problems.push(`out of order: ${what}`);
        }
      }
    }
    if (!calm) problems.push("the page did not settle (Saved, no alert) within 60 s of everything lifted");

    const byKind = new Map<string, number>();
    for (const e of events) byKind.set(e.kind, (byKind.get(e.kind) ?? 0) + 1);
    const unseen = typed.filter((w) => !w.seen);
    const summary = [
      `soak in ${engine}: seed ${SEED}, ${SECONDS} s (again: scripts/soak ${SECONDS} ${SEED} ${engine}; the events come in the same order, at other moments)`,
      `words typed: ${typed.length}, counted ${counted.length}, not counted ${unseen.length} (not seen in the editor after typing)`,
      `events: ${[...byKind].map(([k, c]) => `${k} ${c}`).join(", ")}`,
      // (what the tabs' events did: the most tabs open, the outcomes)
      `tabs: ${events
        .filter((e) => e.kind.startsWith("tab "))
        .map((e) => `${e.kind.slice(4)} ${e.detail?.replace(/^.*: /, "") ?? ""}`.trim())
        .join("; ")}`,
      `accounted for: ${accounted.length}${accounted.length > 0 ? "\n  " + accounted.join("\n  ") : ""}`,
    ].join("\n");
    const report = [
      summary,
      `problems: ${problems.length}${problems.length > 0 ? "\n  " + problems.join("\n  ") : ""}`,
      "the events, and in brackets what the page showed:",
      ...[...events, ...shown.map((e) => ({ ...e, kind: `[${e.kind}`, detail: `${e.detail}]` }))]
        .sort((a, b) => a.t - b.t)
        .map((e) => `  +${(e.t / 1000).toFixed(3)} s ${e.kind}${e.detail ? `: ${e.detail}` : ""}`),
      "words not counted:",
      ...unseen.map((w) => `  ${word(w.n)} at +${(w.t / 1000).toFixed(3)} s: ${w.why}`),
    ].join("\n");
    await info.attach(`soak-${engine}-${SEED}.txt`, { body: report, contentType: "text/plain" });
    console.log(problems.length === 0 ? summary : report);
    expect(problems, report).toEqual([]);
  });
}
