// A block of cells on the clipboard, as spreadsheets have it (DESIGN, "A
// block of cells copied and pasted"): read from tab-separated text, or from
// an HTML table when there is no text, and written as both.
//
// The text is Google Sheets' and Excel's: a tab between cells, a line for
// each row, and a cell that holds a tab or a line break in `"`, its own `"`
// doubled. A `"` that does not open such a field is a character.

export type Block = string[][];

/** The rows of tab-separated text. Text with no tab and no line break is
 * one value, as it is; a last line break ends the last row. Short rows are
 * filled with empty values. */
export function parseTsv(text: string): Block {
  const t = text.replace(/\r\n?/g, "\n");
  if (!/[\t\n]/.test(t)) return [[t]];
  const rows: Block = [[]];
  // (a quoted field: its quotes doubled, then its closing one)
  const quoted = /"((?:[^"]|"")*)"(?=[\t\n]|$)/y;
  let at = 0;
  for (;;) {
    quoted.lastIndex = at;
    const q = t[at] === '"' ? quoted.exec(t) : null;
    let value: string;
    if (q !== null) {
      value = q[1]!.replace(/""/g, '"');
      at = quoted.lastIndex;
    } else {
      let end = at;
      while (end < t.length && t[end] !== "\t" && t[end] !== "\n") end++;
      value = t.slice(at, end);
      at = end;
    }
    rows[rows.length - 1]!.push(value);
    if (at >= t.length) break;
    const newRow = t[at] === "\n";
    at++;
    if (newRow) {
      if (at >= t.length) break;
      rows.push([]);
    }
  }
  return rectangle(rows);
}

/** `rows`, each as long as the longest. */
export function rectangle(rows: Block): Block {
  const width = rows.reduce((w, r) => Math.max(w, r.length), 0);
  for (const r of rows) while (r.length < width) r.push("");
  return rows;
}

/** Tab-separated text, quoted as spreadsheets quote. */
export function writeTsv(block: Block): string {
  const field = (v: string) => (/[\t\n\r]/.test(v) || v.startsWith('"') ? `"${v.replace(/"/g, '""')}"` : v);
  return block.map((r) => r.map(field).join("\t")).join("\n");
}

/** The block as an HTML table, which keeps a cell's lines. */
export function writeHtml(block: Block): string {
  const text = (v: string) => v.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/\n/g, "<br>");
  return `<table>${block.map((r) => `<tr>${r.map((v) => `<td>${text(v)}</td>`).join("")}</tr>`).join("")}</table>`;
}

/** The most columns or rows one HTML cell spans here. */
const SPAN_MOST = 1000;

/** The cells of the first table of `html`, or null where there is none. The
 * document is parsed apart from the page: nothing in it runs or is
 * fetched. A cell that spans has its text in its first place. */
export function htmlBlock(html: string): Block | null {
  const table = new DOMParser().parseFromString(html, "text/html").querySelector("table");
  if (table === null || table.rows.length === 0) return null;
  const rows: Block = [];
  const taken = new Set<string>();
  [...table.rows].forEach((tr, r) => {
    const row = (rows[r] ??= []);
    let c = 0;
    for (const cell of tr.cells) {
      while (taken.has(`${r},${c}`)) c++;
      const copy = cell.cloneNode(true) as HTMLElement;
      for (const x of copy.querySelectorAll("style, script")) x.remove();
      // (the source's own line breaks are spaces; `<br>` is a line)
      const walker = copy.ownerDocument.createTreeWalker(copy, NodeFilter.SHOW_TEXT);
      while (walker.nextNode()) walker.currentNode.nodeValue = walker.currentNode.nodeValue!.replace(/[ \t\r\n]+/g, " ");
      for (const br of copy.querySelectorAll("br")) br.replaceWith("\n");
      const across = Math.min(cell.colSpan, SPAN_MOST);
      const down = Math.min(cell.rowSpan || 1, SPAN_MOST, table.rows.length - r);
      for (let i = 0; i < down; i++) for (let j = 0; j < across; j++) taken.add(`${r + i},${c + j}`);
      row[c] = copy.textContent!.replace(/\u00a0/g, " ").trim();
      c += across;
    }
  });
  // (the places a span covers, and those before them, are empty)
  const width = Math.max(0, ...[...taken].map((k) => Number(k.split(",")[1]) + 1));
  if (width === 0) return null;
  return rows.map((r) => Array.from({ length: width }, (_, c) => r[c] ?? ""));
}

/** What a paste puts in the grid: the clipboard's text, or its HTML table
 * when it has no text. */
export function clipboardBlock(data: DataTransfer): Block | null {
  const text = data.getData("text/plain");
  if (text !== "") return parseTsv(text);
  const html = data.getData("text/html");
  return html === "" ? null : htmlBlock(html);
}

/** `block` repeated over a selection of `rows` by `cols`, when that is a
 * whole number of it each way (as a spreadsheet fills); else the block. */
export function fill(block: Block, rows: number, cols: number): Block {
  const h = block.length;
  const w = block[0]?.length ?? 0;
  if (h === 0 || w === 0 || rows % h !== 0 || cols % w !== 0) return block;
  return Array.from({ length: rows }, (_, r) => Array.from({ length: cols }, (_, c) => block[r % h]![c % w]!));
}

/** A note's cell as a value to copy: a pipe table's `\|` is a `|`, a hard
 * line break a line. */
export function cellValue(source: string): string {
  return source.replace(/\\\n/g, "\n").replace(/\\\|/g, "|");
}
