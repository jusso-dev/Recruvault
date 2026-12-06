import { defineConfig, devices } from '@playwright/test';

// Browser tests for the Laravel for Rust app. They run against a disposable local database and
// a test mailbox (PLAYWRIGHT_TEST=1); global setup refuses anything else.
const port = process.env.E2E_PORT ?? '8100';
const baseURL = `http://127.0.0.1:${port}`;
const databaseURL = process.env.E2E_DATABASE_URL ?? 'postgres://postgres@127.0.0.1:55433/laravel_e2e';

const binary = process.env.E2E_BINARY ?? './target/debug/laravel-rust';
process.env.E2E_BINARY = binary;
const s3Endpoint = process.env.E2E_S3_ENDPOINT ?? 'http://192.168.1.19:4566';
const s3Bucket = process.env.E2E_S3_BUCKET ?? 'recruvault-rust-e2e';

process.env.E2E_DATABASE_URL = databaseURL;
process.env.E2E_S3_ENDPOINT = s3Endpoint;
process.env.E2E_S3_BUCKET = s3Bucket;
process.env.E2E_BASE_URL = baseURL;

const serverEnv = {
    APP_ENV: 'local',
    APP_NAME: 'Recruvault',
    SESSION_COOKIE: 'recruvault_session',
    APP_DEBUG: 'false',
    APP_URL: baseURL,
    SERVER_PORT: port,
    DATABASE_URL: databaseURL,
    PLAYWRIGHT_TEST: '1',
    SCAN_DISABLED: 'true',
    MAIL_MAILER: 'log',
    QUEUE_CONNECTION: 'sync',
    CACHE_STORE: 'database',
    SESSION_DRIVER: 'database',
    SESSION_ENCRYPT: 'true',
    ALLOW_RECRUITER_SIGNUP: 'true',
    RESEND_WEBHOOK_SECRET: 'whsec_' + Buffer.from('e2e-webhook-secret-not-for-production').toString('base64'),
    BOOTSTRAP_TOKEN: 'e2e-bootstrap-token-not-for-production-0001',
    // Object storage is an S3 emulator (Floci on homelab, or any local one), never real AWS. The
    // emulator accepts its public test credentials.
    S3_ENDPOINT: s3Endpoint,
    S3_BUCKET: s3Bucket,
    S3_FORCE_PATH_STYLE: 'true',
    S3_SERVER_SIDE_ENCRYPTION: 'false',
    AWS_REGION: 'us-east-1',
    AWS_ENDPOINT_URL: s3Endpoint,
    AWS_ACCESS_KEY_ID: 'test',
    AWS_SECRET_ACCESS_KEY: 'test',
    BACKUP_R2_ENDPOINT: s3Endpoint,
};

export default defineConfig({
    testDir: './e2e',
    outputDir: './target/playwright',
    globalSetup: './e2e/global-setup.ts',
    fullyParallel: false,
    workers: 1,
    timeout: 120_000,
    expect: { timeout: 12_000 },
    reporter: [['list']],
    use: {
        baseURL,
        ...devices['Desktop Chrome'],
        trace: 'retain-on-failure',
        screenshot: 'only-on-failure',
    },
    webServer: {
        command: binary,
        url: `${baseURL}/up`,
        reuseExistingServer: false,
        timeout: 120_000,
        env: serverEnv,
        stdout: 'ignore',
        stderr: process.env.E2E_SERVER_LOG ? 'pipe' : 'ignore',
    },
});
