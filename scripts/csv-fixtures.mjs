// The CSV and TSV fixtures (DESIGN, "CSV files in the table editor"):
// made-up files, and pandoc's reading of each, which is the oracle for a
// cell's value. Writes crates/panda-core/tests/csv/NAME.csv (or .tsv) and
// NAME.csv.pandoc beside it: the cells as JSON (rows of strings: pandoc's
// inlines as text, a space for Space, a line break for LineBreak), or
// `refused: …` when pandoc does not read the file. The core's test
// `csv::tests::pandoc_agrees` compares them with its own reading, so the
// tests run offline; run this again only to change the fixtures.
//
//     node scripts/csv-fixtures.mjs ../pandadown
//
// pandoc is run through pandadown's pixi environment (its folder is the
// argument), as a program: its source is not read.
import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";

const pandadown = resolve(process.argv[2] ?? "../pandadown");
const dir = new URL("../crates/panda-core/tests/csv/", import.meta.url).pathname;
mkdirSync(dir, { recursive: true });

const FILES = {
  "plain.csv": "name,age,city\nAnn,34,Oslo\nBob,27,Lima\n",
  "no-final-break.csv": "a,b\n1,2",
  "crlf.csv": "a,b\r\n1,2\r\n3,4\r\n",
  "quoted-comma.csv": 'item,price\n"Nuts, salted",3.50\n"Tea","1,20"\n',
  "escaped-quotes.csv": 'who,said\nAnn,"She said ""hi"""\nBob,""""\n',
  "line-in-cell.csv": 'k,v\nnote,"first line\nsecond line"\nlast,x\n',
  "crlf-in-cell.csv": 'k,v\r\nnote,"one\r\ntwo"\r\n',
  "empty-cells.csv": "a,b,c\n,,\n1,,3\n,2,\n",
  "short-rows.csv": "a,b,c\n1\n1,2\n",
  "long-rows.csv": "a,b\n1,2,3,4\n5,6\n",
  "unicode.csv": "城市,人口,注\nZürich,421878,é́\n東京,🙂,Ωmega\n",
  "spaces-quoted.csv": 'a,b\n"  lead","trail  "\n',
  "spaces-plain.csv": "a,b\n  lead ,x  y\n",
  "one-column.csv": "title\nfirst\nsecond\n",
  "head-only.csv": "only,a,head\n",
  "trailing-delimiter.csv": "a,b,\n1,2,\n",
  "empty-quoted.csv": 'a,b\n"",x\n"",""\n',
  "markdown-like.csv": "md,more\n*emph*,`code`\n# not a heading,1. not a list\n",
  "tab-in-csv.csv": "a,b\nx\ty,z\n",
  "numbers.csv": "n,f,e\n1,-2.5,1e10\n007,0x1F,NaN\n",
  "quote-inside.csv": 'a,b\nit"s,5" tall\n',
  "space-before-quote.csv": 'a,b\n "x" ,y\n',
  "blank-line-middle.csv": "a\n\nb\n",
  "text-after-quote.csv": 'a,b\n"x"y,z\n',
  "unclosed-quote.csv": 'a,b\n"open,z\n',
  "plain.tsv": "name\tage\nAnn\t34\nBob\t27\n",
  "quotes.tsv": 'a\tb\n"x"\t"y, z"\n',
  "empty-cells.tsv": "a\tb\tc\n\t\t\n1\t\t3\n",
  "unicode.tsv": "城市\t注\n東京\t🙂 Ωmega\n",
  "backslashes.tsv": "a\tb\n1\\t2\tx\\ny\n",
  "short-rows.tsv": "a\tb\tc\n1\n",
};

/** pandoc's inlines as text. */
function inlines(xs) {
  return xs
    .map((x) => {
      switch (x.t) {
        case "Str":
          return x.c;
        case "Space":
          return " ";
        case "SoftBreak":
        case "LineBreak":
          return "\n";
        default:
          return `<${x.t}>`;
      }
    })
    .join("");
}

function cell(c) {
  // [attr, align, rowspan, colspan, blocks]
  return c[4].map((b) => (b.t === "Plain" || b.t === "Para" ? inlines(b.c) : `<${b.t}>`)).join("\n");
}

function rows(rs) {
  return rs.map((r) => r[1].map(cell));
}

for (const [name, text] of Object.entries(FILES)) {
  const path = join(dir, name);
  writeFileSync(path, text);
  const from = name.endsWith(".tsv") ? "tsv" : "csv";
  let out;
  try {
    const json = execFileSync("pixi", ["run", "-q", "pandoc", "-f", from, "-t", "json", path], {
      cwd: pandadown,
      encoding: "utf8",
      stdio: ["ignore", "pipe", "pipe"],
    });
    const table = JSON.parse(json).blocks[0].c;
    const head = table[3][1];
    const bodies = table[4].flatMap((b) => b[3]);
    out = JSON.stringify([...rows(head), ...rows(bodies)]);
  } catch (e) {
    const why = String(e.stderr ?? e.message)
      .trim()
      .split("\n")
      .join(" ")
      .replace(/\s+/g, " ")
      .replace(/^Error at "[^"]*" /, "");
    out = `refused: ${why}`;
  }
  writeFileSync(`${path}.pandoc`, `${out}\n`);
  console.log(`${name}: ${out.slice(0, 100)}`);
}
