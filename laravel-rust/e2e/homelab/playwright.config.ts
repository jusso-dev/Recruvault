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
        // Caddy's internal CA is added to the container's NSS store before the run, so the browser
        // verifies the test origin's certificate like any other; Node trusts it via
        // NODE_EXTRA_CA_CERTS. Verification stays on.
    },
});
