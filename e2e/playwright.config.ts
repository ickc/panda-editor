import { defineConfig, devices } from "@playwright/test";

import type { FocusRule } from "./tests/focusrule";

// Run by scripts/e2e, inside the Playwright container, against a
// `panda serve` it started on the host: PANDA_URL is that server and
// PANDA_LIBRARY its (temporary) library, mounted at the same path.
if (!process.env.PANDA_URL || !process.env.PANDA_LIBRARY) {
  throw new Error("PANDA_URL and PANDA_LIBRARY must be set: run scripts/e2e");
}

/** The tests of the projects that run last (below). */
const LAST = ["settings.spec.ts", "memory.spec.ts", "formatsave.spec.ts", "mathfonts.spec.ts", "shots.spec.ts"];

/** Safari's focus rule (tests/focusrule.ts) in every WebKit project:
 * the shells are macOS's and iOS's WebKit, and Linux's focuses a clicked
 * button where theirs does not. Chromium and Firefox keep their own (they
 * focus it, on a Mac too). */
const apple = { focusRule: "apple" as FocusRule };

export default defineConfig<{ focusRule: FocusRule }>({
  testDir: "tests",
  globalSetup: "./global-setup.ts",
  timeout: 30_000,
  expect: { timeout: 10_000 },
  fullyParallel: true,
  // Each worker is a browser of many processes and threads, and the
  // container allows 2048 of them: sixteen workers (half of 32 cores)
  // ran out. Fewer also keeps the recorded times steadier.
  workers: 8,
  forbidOnly: true,
  retries: 0,
  reporter: [["list"], ["json", { outputFile: "test-results/results.json" }]],
  use: {
    baseURL: process.env.PANDA_URL,
    trace: "retain-on-failure",
  },
  // WebKit first: the first shells are macOS and iOS (DESIGN, decision 5)
  projects: [
    { name: "webkit", use: { ...devices["Desktop Safari"], ...apple }, testIgnore: LAST },
    { name: "chromium", use: { ...devices["Desktop Chrome"] }, testIgnore: LAST },
    { name: "firefox", use: { ...devices["Desktop Firefox"] }, testIgnore: LAST },
    // An iPhone and an iPad (Safari, so WebKit): the small screens'
    // tests only. A real on-screen keyboard cannot be tested here.
    { name: "iphone", use: { ...devices["iPhone 15"], ...apple }, testMatch: ["small.spec.ts", "reading.spec.ts", "tableeditor.spec.ts", "trust.spec.ts", "strip.spec.ts", "switcher.spec.ts", "git.spec.ts", "remote.spec.ts", "plugins.spec.ts"] },
    { name: "ipad", use: { ...devices["iPad Pro 11"], ...apple }, testMatch: ["small.spec.ts", "reading.spec.ts", "strip.spec.ts", "switcher.spec.ts"] },
    // After all the others, in WebKit alone: the tests that write the
    // person's settings file, which changes the look of every page of the
    // one server (a font size would move the scroll tests' lines), and
    // what the page remembers, which a server keeps for all its pages (the
    // one under a secret path); and the screenshots of the look, made
    // while nothing else runs.
    {
      name: "settings",
      use: { ...devices["Desktop Safari"], ...apple },
      testMatch: ["settings.spec.ts", "memory.spec.ts"],
      dependencies: ["webkit", "chromium", "firefox", "iphone", "ipad"],
    },
    // Cmd-S formatting with `format_on_save`, named in the settings file:
    // after it, in the three engines one after another
    // (tests/formatsave.spec.ts)
    { name: "format-save", use: { ...devices["Desktop Safari"], ...apple }, testMatch: "formatsave.spec.ts", dependencies: ["settings"] },
    { name: "format-save-chromium", use: { ...devices["Desktop Chrome"] }, testMatch: "formatsave.spec.ts", dependencies: ["format-save"] },
    { name: "format-save-firefox", use: { ...devices["Desktop Firefox"] }, testMatch: "formatsave.spec.ts", dependencies: ["format-save-chromium"] },
    // The formulas' fonts, each named in the settings file: after it, in
    // the three engines one after another (tests/mathfonts.spec.ts)
    { name: "math-fonts", use: { ...devices["Desktop Safari"], ...apple }, testMatch: "mathfonts.spec.ts", dependencies: ["format-save-firefox"] },
    { name: "math-fonts-chromium", use: { ...devices["Desktop Chrome"] }, testMatch: "mathfonts.spec.ts", dependencies: ["math-fonts"] },
    { name: "math-fonts-firefox", use: { ...devices["Desktop Firefox"] }, testMatch: "mathfonts.spec.ts", dependencies: ["math-fonts-chromium"] },
    // and after them, when the settings file is gone again
    { name: "shots", use: { ...devices["Desktop Safari"], ...apple }, testMatch: "shots.spec.ts", dependencies: ["math-fonts-firefox"] },
  ],
});
