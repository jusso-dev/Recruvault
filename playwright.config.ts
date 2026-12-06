import { defineConfig, devices } from "@playwright/test";
import { loadEnvConfig } from "@next/env";

loadEnvConfig(process.cwd());

// Keep browser tests off the ordinary development port so the suite always
// launches with its test mailbox, scanner, and Inngest configuration.
const baseURL = process.env.E2E_BASE_URL ?? "http://localhost:3100";
const serverURL = new URL(baseURL);
const serverHostname = serverURL.hostname;
const serverPort = serverURL.port || (serverURL.protocol === "https:" ? "443" : "80");
// Override when another Inngest dev server already holds the defaults. The
// connect gateway and gRPC ports move with it so two suites can coexist.
const inngestPort = process.env.E2E_INNGEST_PORT ?? "8289";
const inngestExtraPorts = process.env.E2E_INNGEST_PORT
  ? [
      `--connect-gateway-port ${Number(inngestPort) + 1}`,
      `--connect-gateway-grpc-port ${Number(inngestPort) + 2}`,
      `--connect-executor-grpc-port ${Number(inngestPort) + 3}`,
    ].join(" ")
  : "";
// Keep in step with the inngest service in docker-compose.yml.
const inngestImage =
  "inngest/inngest:v1.46.0@sha256:9c4a2413bdbfa31a94ff54c32ae2dcc6613dbee84bc76db6cf6644d19e357e3e";
const inngestContainer = `recruvault-e2e-inngest-${inngestPort}`;

export default defineConfig({
  testDir: "./e2e",
  outputDir: "./test-results/playwright",
  globalSetup: "./e2e/global-setup.ts",
  fullyParallel: false,
  workers: 1,
  retries: process.env.CI ? 1 : 0,
  timeout: 90_000,
  expect: { timeout: 12_000 },
  reporter: process.env.CI
    ? [["line"], ["html", { open: "never" }]]
    : [["list"], ["html", { open: "never" }]],
  use: {
    baseURL,
    ...devices["Desktop Chrome"],
    viewport: { width: 1440, height: 1000 },
    permissions: ["clipboard-read", "clipboard-write"],
    trace: "retain-on-failure",
    screenshot: "only-on-failure",
    video: "retain-on-failure",
  },
  webServer: [
    {
      name: "Recruvault",
      command: `npm run dev -- --hostname ${serverHostname} --port ${serverPort}`,
      // Liveness, not "/": the server starts before global setup migrates a
      // fresh database, and pages query the schema.
      url: `${baseURL}/api/live`,
      timeout: 120_000,
      reuseExistingServer: false,
      env: {
        ...process.env,
        APP_URL: baseURL,
        ALLOW_RECRUITER_SIGNUP: "true",
        INNGEST_DEV: `http://127.0.0.1:${inngestPort}`,
        NEXT_DIST_DIR: ".next-e2e",
        RESEND_API_KEY: "",
        SCAN_DISABLED: "true",
        PLAYWRIGHT_TEST: "1",
        BOOTSTRAP_TOKEN: "e2e-bootstrap-token-not-for-production",
        // Synthetic svix secret so the security matrix can sign webhook calls.
        RESEND_WEBHOOK_SECRET:
          "whsec_" + Buffer.from("e2e-webhook-secret-not-for-production").toString("base64"),
      },
      stdout: "pipe",
      stderr: "pipe",
    },
    {
      // The digest-pinned dev-server image from docker-compose.yml, not the
      // inngest-cli npm package: its installer needs tar 7, which has
      // unpatched advisories. Host networking lets it reach the app on
      // localhost. The fixed name clears a container left by a killed run.
      name: "Inngest",
      command: [
        `docker rm -f ${inngestContainer} >/dev/null 2>&1;`,
        `docker run --rm --name ${inngestContainer} --network host ${inngestImage}`,
        `inngest dev --no-discovery --sdk-url ${baseURL}/api/inngest --port ${inngestPort} ${inngestExtraPorts}`,
      ]
        .join(" ")
        .trim(),
      url: `http://127.0.0.1:${inngestPort}`,
      timeout: 120_000,
      reuseExistingServer: false,
      // SIGTERM reaches `docker run`, which stops and removes the container.
      gracefulShutdown: { signal: "SIGTERM", timeout: 10_000 },
      stdout: "ignore",
      stderr: "pipe",
    },
  ],
});
