import { defineConfig, devices } from "@playwright/test";

// Run by scripts/e2e, inside the Playwright container, against a
// `panda serve` it started on the host: PANDA_URL is that server and
// PANDA_VAULT its (temporary) vault, mounted at the same path.
if (!process.env.PANDA_URL || !process.env.PANDA_VAULT) {
  throw new Error("PANDA_URL and PANDA_VAULT must be set: run scripts/e2e");
}

export default defineConfig({
  testDir: "tests",
  timeout: 30_000,
  expect: { timeout: 10_000 },
  fullyParallel: true,
  forbidOnly: true,
  retries: 0,
  reporter: [["list"], ["json", { outputFile: "test-results/results.json" }]],
  use: {
    baseURL: process.env.PANDA_URL,
    trace: "retain-on-failure",
  },
  // WebKit first: the first shells are macOS and iOS (DESIGN, decision 5)
  projects: [
    { name: "webkit", use: { ...devices["Desktop Safari"] } },
    { name: "chromium", use: { ...devices["Desktop Chrome"] } },
    { name: "firefox", use: { ...devices["Desktop Firefox"] } },
  ],
});
