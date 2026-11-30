// Before the tests: a library of a few thousand generated files under
// `many/` (nested folders), so that the tree, the filter and the
// quick-open are tested at a realistic size and more. Generated here, into
// the temporary copy of the library scripts/e2e made; never committed.

import * as fs from "node:fs";
import * as path from "node:path";

/** How many files `many/` holds. */
export const MANY = 3000;

export default function globalSetup(): void {
  const library = process.env.PANDA_LIBRARY ?? "";
  if (library === "") throw new Error("PANDA_LIBRARY must be set: run scripts/e2e");
  const topics = ["algebra", "biology", "chemistry", "drafts", "economics", "physics", "reading", "travel"];
  for (let i = 0; i < MANY; i++) {
    const topic = topics[i % topics.length]!;
    const year = 2010 + (Math.floor(i / topics.length) % 15);
    const dir = path.join(library, "many", topic, String(year), `part-${Math.floor(i / 400)}`);
    fs.mkdirSync(dir, { recursive: true });
    fs.writeFileSync(path.join(dir, `note ${String(i).padStart(4, "0")} ${topic}.md`), `# Note ${i}\n\nAbout ${topic}.\n`);
  }
}
