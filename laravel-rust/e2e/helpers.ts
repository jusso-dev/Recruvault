import { readdir, readFile } from 'node:fs/promises';

import { expect, type Page } from '@playwright/test';

const OUTBOX = process.env.E2E_OUTBOX ?? '../.playwright/outbox';
export const BOOTSTRAP_TOKEN = 'e2e-bootstrap-token-not-for-production-0001';

export interface TestEmail {
    to: string;
    subject: string;
    ctaUrl: string | null;
    code: string | null;
    createdAt: string;
}

/** Waits for the newest email to `to` whose subject matches, sent after `after`. */
export async function waitForEmail(to: string, subject: string | RegExp, after = 0): Promise<TestEmail> {
    for (let attempt = 0; attempt < 150; attempt += 1) {
        const files = await readdir(OUTBOX).catch(() => [] as string[]);
        const rows = await Promise.all(
            files
                .filter((file) => file.endsWith('.json'))
                .map(async (file) => JSON.parse(await readFile(`${OUTBOX}/${file}`, 'utf8')) as TestEmail),
        );
        const found = rows
            .sort((a, b) => b.createdAt.localeCompare(a.createdAt))
            .find(
                (email) =>
                    email.to === to.toLowerCase() &&
                    new Date(email.createdAt).getTime() >= after &&
                    (typeof subject === 'string' ? email.subject === subject : subject.test(email.subject)),
            );
        if (found) return found;
        await new Promise((resolve) => setTimeout(resolve, 100));
    }
    throw new Error(`No test email arrived for ${to} with subject ${String(subject)}.`);
}

/** The toast, found by its dismiss button so inline status text never matches. */
export function toast(page: Page) {
    return page.getByRole('button', { name: 'Dismiss notification' }).locator('..');
}

/** Generates a key in the browser, confirms it, and returns it for later unlocks. */
export async function fillEncryptionKey(page: Page) {
    await page.getByRole('button', { name: 'Generate encryption key' }).click();
    const key = await page.getByLabel('Encryption key', { exact: true }).inputValue();
    await page.getByLabel('Confirm encryption key').fill(key);
    await page.getByRole('checkbox', { name: /saved this encryption key/i }).check();
    return key;
}

/** Follows the emailed verification link in a clean browser, as a person on another device would. */
export async function verifyFromEmail(page: Page, email: string, after: number) {
    const mail = await waitForEmail(email, 'Verify your email: Recruvault', after);
    expect(mail.ctaUrl).toBeTruthy();
    await page.goto(mail.ctaUrl!);
}
