// Code coloured (DESIGN, "Code coloured"): the languages CodeMirror
// knows (@codemirror/language-data's list), found by a name, each one's
// parser loaded the first time it is met, and the colours of a text in
// it (CodeMirror's highlighter: a class `tok-` and the token's kind, which
// grounds.css colours). Nothing here knows Markdown: the editor's code
// blocks, the preview's and files of code (textmode.ts) use it alike.
//
// Each language's parser is a file of its own, fetched when first wanted.
// A phone whose network comes and goes can lose that one request: it is
// tried again, as the formulas' code is (mathload.ts), a few times with
// growing waits and whenever the page may be back on the network; the
// code is shown uncoloured meanwhile, and the person is told only when
// it stays failed.
//
// Only erasable TypeScript, so that Node can run the tests on this file
// as it is.

import { LanguageDescription, type LanguageSupport } from "@codemirror/language";
import { type Parser, type Tree, TreeFragment } from "@lezer/common";
import { classHighlighter, highlightTree } from "@lezer/highlight";

/** The waits between the tries by themselves, in milliseconds. */
const WAITS = [1000, 4000, 15000];

/** The name a class gives: as written, but for Quarto's braces (pandoc
 * reads ```` ```{python} ```` as the class `{python}`), and in lower
 * case. */
export function languageName(cls: string): string {
  return cls.trim().replace(/^\{/, "").replace(/\}$/, "").trim().toLowerCase();
}

/** Names that say "plain text" (LaTeX's list of extensions has `text`). */
const PLAIN = new Set(["text", "txt", "plain", "plaintext"]);

/** The language `name` (a `languageName`) is among `languages`: by its
 * name or an alias (`python`, `js`), else by a file extension (`py`,
 * `rs`); null for none, and for plain text. Not CodeMirror's fuzzy
 * match, which finds a name inside another (`text` would be LaTeX's
 * `tex`). */
export function findLanguage(languages: readonly LanguageDescription[], name: string): LanguageDescription | null {
  if (name === "" || PLAIN.has(name)) return null;
  return LanguageDescription.matchLanguageName(languages, name, false) ?? languages.find((l) => l.extensions.includes(name)) ?? null;
}

/** Something fetched, tried again until it arrives. */
interface Fetch {
  load: () => Promise<unknown>;
  failures: number;
  trying: boolean;
  /** Every quick try failed (the person was told). */
  stays: boolean;
  timer: ReturnType<typeof setTimeout> | undefined;
}

/** What is on its way: the list of languages (its own file, so that the
 * page's first load does not carry it), and each language's parser. */
const fetching = new Map<unknown, Fetch>();
const arrivedListeners = new Set<() => void>();
let told: (state: "failed" | "arrived") => void = () => {};
let registry: readonly LanguageDescription[] | null = null;
const REGISTRY = "registry";

/** Who to tell when a language's code stays failed (every quick try
 * failed), and when it arrives after that (main.ts: the page's notice). */
export function onCodeLoading(f: (state: "failed" | "arrived") => void): void {
  told = f;
}

/** Calls `f` whenever code arrives (a language's parser, or the list of
 * languages): what waited for it is coloured then. Returns what stops
 * it. */
export function onCodeArrived(f: () => void): () => void {
  arrivedListeners.add(f);
  return () => arrivedListeners.delete(f);
}

/** The languages, or null while their list is on its way (it is asked
 * for). */
function languages(): readonly LanguageDescription[] | null {
  if (registry === null) {
    fetchCode(REGISTRY, () =>
      import("@codemirror/language-data").then((m) => {
        registry = m.languages;
      }),
    );
  }
  return registry;
}

/** The parser of the language `cls` names: null when there is none (the
 * text stays plain), undefined while code is on its way (it is asked
 * for, and `onCodeArrived` says when it is here). */
export function parserFor(cls: string): Parser | null | undefined {
  const all = languages();
  if (all === null) return undefined;
  const l = findLanguage(all, languageName(cls));
  if (l === null) return null;
  if (l.support !== undefined) return l.support.language.parser;
  // (`load` asks for the module again after a failure: CodeMirror forgets
  // a failed load, and the browsers fetch a module again when the same
  // `import()` is repeated after a failure, mathload.ts)
  fetchCode(l, () => l.load());
  return undefined;
}

/** The language of a file by its name, as `LanguageDescription.matchFilename`
 * finds it (a name CodeMirror knows whole, as `Dockerfile` or
 * `CMakeLists.txt`, then its extension), the extension also in lower
 * case (`X.PY`); null for none, and for plain text (`.txt`, `.text`,
 * whose extension LaTeX lists). */
export function fileLanguage(languages: readonly LanguageDescription[], name: string): LanguageDescription | null {
  const base = name.slice(name.lastIndexOf("/") + 1);
  const whole = languages.find((l) => l.filename?.test(base));
  if (whole !== undefined) return whole;
  const ext = /\.([^.]+)$/.exec(base)?.[1] ?? "";
  if (ext === "" || PLAIN.has(ext.toLowerCase())) return null;
  return languages.find((l) => l.extensions.includes(ext)) ?? languages.find((l) => l.extensions.includes(ext.toLowerCase())) ?? null;
}

/** The language support of the file `name`: null when there is none (the
 * text stays plain), undefined while code is on its way (it is asked
 * for, and `onCodeArrived` says when it is here). */
export function supportForFile(name: string): LanguageSupport | null | undefined {
  const all = languages();
  if (all === null) return undefined;
  const l = fileLanguage(all, name);
  if (l === null) return null;
  if (l.support !== undefined) return l.support;
  fetchCode(l, () => l.load());
  return undefined;
}

/** Tries again now what failed (the network may be back). */
export function retryCode(): void {
  for (const f of fetching.values()) if (f.failures > 0) attempt(f);
}

function fetchCode(key: unknown, load: () => Promise<unknown>): void {
  let f = fetching.get(key);
  if (f === undefined) {
    f = { load, failures: 0, trying: false, stays: false, timer: undefined };
    fetching.set(key, f);
    attempt(f);
  }
}

function attempt(f: Fetch): void {
  if (f.trying) return;
  f.trying = true;
  clearTimeout(f.timer);
  f.load().then(
    () => {
      f.trying = false;
      for (const [k, v] of fetching) if (v === f) fetching.delete(k);
      if (f.stays && ![...fetching.values()].some((o) => o.stays)) told("arrived");
      for (const g of [...arrivedListeners]) g();
    },
    () => {
      f.trying = false;
      f.failures++;
      const wait = WAITS[f.failures - 1];
      if (wait !== undefined) f.timer = setTimeout(() => attempt(f), wait);
      else if (!f.stays) {
        f.stays = true;
        told("failed");
      }
    },
  );
}

// ---- trees

/** A text of this length or more is parsed from the tree of a text it
 * shares most with, when there is one (typing in a long block): Lezer
 * reuses what the change did not touch. */
const REUSE_FROM = 2000;
/** How many of the newest trees of a language are looked at for that. */
const REUSE_CANDIDATES = 4;
/** What the cache keeps at most: trees, and their texts' length. */
const CACHE_TREES = 100;
const CACHE_CHARS = 600_000;

interface Parsed {
  language: string;
  text: string;
  tree: Tree;
}

/** The trees made, the newest last, by their language and text. */
const trees = new Map<string, Parsed>();
let cachedChars = 0;

function remember(key: string, p: Parsed): void {
  trees.set(key, p);
  cachedChars += p.text.length;
  for (const [k, old] of trees) {
    if (trees.size <= CACHE_TREES && cachedChars <= CACHE_CHARS) break;
    trees.delete(k);
    cachedChars -= old.text.length;
  }
}

/** How much of `a` and `b` is the same at their start, and after that at
 * their end. */
export function shared(a: string, b: string): [number, number] {
  const most = Math.min(a.length, b.length);
  let head = 0;
  while (head < most && a.charCodeAt(head) === b.charCodeAt(head)) head++;
  let tail = 0;
  while (tail < most - head && a.charCodeAt(a.length - 1 - tail) === b.charCodeAt(b.length - 1 - tail)) tail++;
  return [head, tail];
}

/** The tree of `text` in `language` (a name, for the cache) by `parser`:
 * made once for a text, and from the tree of a similar text when the
 * text is long. */
export function treeOf(language: string, parser: Parser, text: string): Tree {
  const key = `${language}\n${text}`;
  const known = trees.get(key);
  if (known !== undefined) {
    // (the newest last)
    trees.delete(key);
    trees.set(key, known);
    return known.tree;
  }
  let fragments: readonly TreeFragment[] | undefined;
  if (text.length >= REUSE_FROM) {
    let best: Parsed | null = null;
    let most = text.length / 2;
    let change: [number, number] = [0, 0];
    // (the newest few of the language: typing makes one a key)
    const candidates = [...trees.values()].filter((p) => p.language === language && p.text.length >= REUSE_FROM).slice(-REUSE_CANDIDATES);
    for (const p of candidates) {
      const [head, tail] = shared(p.text, text);
      if (head + tail > most) {
        most = head + tail;
        best = p;
        change = [head, tail];
      }
    }
    if (best !== null) {
      const [head, tail] = change;
      fragments = TreeFragment.applyChanges(TreeFragment.addTree(best.tree), [
        { fromA: head, toA: best.text.length - tail, fromB: head, toB: text.length - tail },
      ]);
    }
  }
  const tree = parser.parse(text, fragments);
  remember(key, { language, text, tree });
  return tree;
}

/** The coloured tokens of `tree` between `from` and `to`: `put` is given
 * each one's place and its classes (`tok-keyword`, ...). */
export function tokensOf(tree: Tree, from: number, to: number, put: (from: number, to: number, classes: string) => void): void {
  highlightTree(tree, classHighlighter, put, from, to);
}
