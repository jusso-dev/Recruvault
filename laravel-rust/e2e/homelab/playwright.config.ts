import { defineConfig, devices } from '@playwright/test';

// The homelab run: the app is already up in the compose stack, so no web server is started here.
export default defineConfig({
    testDir: '..',
    testMatch: ['recruvault.spec.ts', 'security-matrix.spec.ts'],
    outputDir: '/tmp/playwright-results',
    globalSetup: '../global-setup.ts',
    fullyParallel: false,
    workers: 1,
    timeout: 180_000,
    expect: { timeout: 20_000 },
    reporter: [['list']],
    use: {
        baseURL: process.env.E2E_BASE_URL,
        ...devices['Desktop Chrome'],
        trace: 'retain-on-failure',
        // The app encrypts Inertia history, which needs a secure context. Production serves HTTPS;
        // inside this private test network the plain-HTTP origin is treated as one.
        launchOptions: { args: [`--unsafely-treat-insecure-origin-as-secure=${process.env.E2E_BASE_URL}`] },
    },
});
