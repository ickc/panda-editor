import { defineConfig, devices } from "@playwright/test";

// Run by scripts/e2e, inside the Playwright container, against a
// `panda serve` it started on the host: PANDA_URL is that server and
// PANDA_VAULT its (temporary) vault, mounted at the same path.
if (!process.env.PANDA_URL || !process.env.PANDA_VAULT) {
  throw new Error("PANDA_URL and PANDA_VAULT must be set: run scripts/e2e");
}

/** The tests of the projects that run last (below). */
const LAST = ["settings.spec.ts", "memory.spec.ts", "shots.spec.ts"];

export default defineConfig({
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
    { name: "webkit", use: { ...devices["Desktop Safari"] }, testIgnore: LAST },
    { name: "chromium", use: { ...devices["Desktop Chrome"] }, testIgnore: LAST },
    { name: "firefox", use: { ...devices["Desktop Firefox"] }, testIgnore: LAST },
    // An iPhone and an iPad (Safari, so WebKit): the small screens'
    // tests only. A real on-screen keyboard cannot be tested here.
    { name: "iphone", use: { ...devices["iPhone 15"] }, testMatch: ["small.spec.ts", "reading.spec.ts", "tableeditor.spec.ts"] },
    { name: "ipad", use: { ...devices["iPad Pro 11"] }, testMatch: ["small.spec.ts", "reading.spec.ts"] },
    // After all the others, in WebKit alone: the tests that write the
    // person's settings file, which changes the look of every page of the
    // one server (a font size would move the scroll tests' lines), and
    // what the page remembers, which a server keeps for all its pages (the
    // one under a secret path); and the screenshots of the look, made
    // while nothing else runs.
    {
      name: "settings",
      use: { ...devices["Desktop Safari"] },
      testMatch: ["settings.spec.ts", "memory.spec.ts"],
      dependencies: ["webkit", "chromium", "firefox", "iphone", "ipad"],
    },
    // and after it, when the settings file is gone again
    { name: "shots", use: { ...devices["Desktop Safari"] }, testMatch: "shots.spec.ts", dependencies: ["settings"] },
  ],
});
