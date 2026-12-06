import { execFileSync } from 'node:child_process';
import { mkdirSync, rmSync } from 'node:fs';

/** Migrates a fresh, local-only database and empties the test mailbox. */
export default function globalSetup() {
    const url = new URL(process.env.E2E_DATABASE_URL!);
    if (!['127.0.0.1', 'localhost', '::1'].includes(url.hostname) || !url.pathname.endsWith('_e2e')) {
        throw new Error('Refusing to reset a database that is not a local *_e2e database.');
    }

    execFileSync('./target/debug/laravel-rust', ['migrate:fresh', '--force'], {
        env: { ...process.env, DATABASE_URL: url.toString(), APP_ENV: 'local' },
        stdio: 'inherit',
    });

    rmSync('../.playwright/outbox', { recursive: true, force: true });
    mkdirSync('../.playwright/outbox', { recursive: true });
}
