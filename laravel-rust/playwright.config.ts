import { defineConfig, devices } from '@playwright/test';

// Browser tests for the Laravel for Rust app. They run against a disposable local database and
// a test mailbox (PLAYWRIGHT_TEST=1); global setup refuses anything else.
const port = process.env.E2E_PORT ?? '8100';
const baseURL = `http://127.0.0.1:${port}`;
const databaseURL = process.env.E2E_DATABASE_URL ?? 'postgres://postgres@127.0.0.1:55433/laravel_e2e';

process.env.E2E_DATABASE_URL = databaseURL;
process.env.E2E_BASE_URL = baseURL;

const serverEnv = {
    APP_ENV: 'local',
    APP_DEBUG: 'false',
    APP_URL: baseURL,
    SERVER_PORT: port,
    DATABASE_URL: databaseURL,
    PLAYWRIGHT_TEST: '1',
    SCAN_DISABLED: 'true',
    MAIL_MAILER: 'log',
    QUEUE_CONNECTION: 'sync',
    BOOTSTRAP_TOKEN: 'e2e-bootstrap-token-not-for-production-0001',
    // A closed local port: the suite never reaches real object storage.
    S3_ENDPOINT: 'http://127.0.0.1:9',
    S3_FORCE_PATH_STYLE: 'true',
    AWS_ACCESS_KEY_ID: 'e2e',
    AWS_SECRET_ACCESS_KEY: 'e2e',
};

export default defineConfig({
    testDir: './e2e',
    outputDir: './target/playwright',
    globalSetup: './e2e/global-setup.ts',
    fullyParallel: false,
    workers: 1,
    timeout: 90_000,
    expect: { timeout: 12_000 },
    reporter: [['list']],
    use: {
        baseURL,
        ...devices['Desktop Chrome'],
        trace: 'retain-on-failure',
        screenshot: 'only-on-failure',
    },
    webServer: {
        command: './target/debug/laravel-rust',
        url: `${baseURL}/up`,
        reuseExistingServer: false,
        timeout: 120_000,
        env: serverEnv,
        stdout: 'ignore',
        stderr: 'pipe',
    },
});
