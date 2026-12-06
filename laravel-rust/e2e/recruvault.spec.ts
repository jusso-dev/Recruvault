import { fileURLToPath } from 'node:url';

import { Client } from '@modelcontextprotocol/sdk/client/index.js';
import { StdioClientTransport } from '@modelcontextprotocol/sdk/client/stdio.js';
import { expect, test, type Browser, type Page } from '@playwright/test';

import { BOOTSTRAP_TOKEN, fillEncryptionKey, toast, verifyFromEmail, waitForEmail } from './helpers';

test.describe.configure({ mode: 'serial' });

const owner = { first: 'Olivia', last: 'Hart', email: 'owner@e2e.recruvault.test', password: 'E2eSecure!123x' };
const seeker = { name: 'Jordan Lee', email: 'seeker@e2e.recruvault.test', password: 'E2eSecure!123x' };
const candidate = 'candidate@e2e.recruvault.test';
const organisation = 'Acacia Talent Partners';
const roleTitle = 'Senior Systems Engineer, NV1';

let ownerKey = '';
let invitationUrl = '';
let apiKey = '';

async function unlock(page: Page, key: string) {
    if (!new URL(page.url()).pathname.startsWith('/vault/unlock')) return;
    await page.getByLabel('Encryption key', { exact: true }).fill(key);
    await page.getByRole('button', { name: 'Unlock vault' }).click();
    await page.waitForURL((url) => !url.pathname.startsWith('/vault/unlock'));
}

async function signIn(browser: Browser, email: string, password: string) {
    const context = await browser.newContext();
    const page = await context.newPage();
    await page.goto('/sign-in');
    await page.getByLabel('Email').fill(email);
    await page.getByLabel('Password').fill(password);
    await page.getByRole('button', { name: 'Sign in' }).click();
    await page.waitForURL((url) => url.pathname !== '/sign-in');
    return page;
}

test('the first owner claims the install and lands on the dashboard', async ({ page }) => {
    await page.goto('/setup');
    await expect(page.getByRole('heading', { name: 'Set up your recruiter workspace' })).toBeVisible();
    await page.getByLabel('First name').fill(owner.first);
    await page.getByLabel('Last name').fill(owner.last);
    await page.getByLabel('Work email').fill(owner.email);
    await page.getByLabel('Password').fill(owner.password);
    const sent = Date.now();
    await page.getByRole('button', { name: 'Create owner account' }).click();
    await expect(page.getByRole('heading', { name: 'Verify your email' })).toBeVisible();

    await verifyFromEmail(page, owner.email, sent);
    await page.goto('/setup');
    await expect(page.getByText('step 3 of 3')).toBeVisible();

    await page.getByLabel('Organisation name').fill(organisation);
    await page.getByLabel('Bootstrap token').fill('not-the-bootstrap-token-for-this-install');
    ownerKey = await fillEncryptionKey(page);
    await page.getByRole('button', { name: 'Create workspace' }).click();
    await expect(toast(page)).toBeVisible();
    await expect(page).toHaveURL(/\/setup/);

    await page.getByLabel('Bootstrap token').fill(BOOTSTRAP_TOKEN);
    await page.getByRole('button', { name: 'Create workspace' }).click();
    await page.waitForURL('**/dashboard');
    await expect(page.getByRole('heading', { name: 'Placement dashboard' })).toBeVisible();
    await expect(page.getByRole('complementary').getByText(organisation, { exact: true })).toBeVisible();

    // The install is claimed: setup now sends visitors to sign in.
    await page.context().clearCookies();
    await page.goto('/setup');
    await page.waitForURL('**/sign-in');
});

test('a recruiter creates a role and sends a secure link', async ({ browser }) => {
    const page = await signIn(browser, owner.email, owner.password);
    await page.goto('/dashboard/requests/new');
    await unlock(page, ownerKey);
    await page.getByLabel('Title').fill(roleTitle);
    await page.getByLabel('Skills and keywords').fill('Azure, incident response');
    await page.getByLabel('Location').fill('Canberra, ACT');
    await page.getByRole('button', { name: 'Create role' }).click();
    await page.waitForURL(/\/dashboard\/requests\/[0-9a-f-]{36}$/);
    await expect(page.getByRole('heading', { name: roleTitle })).toBeVisible();

    const sent = Date.now();
    await page.getByLabel('Candidate email').fill(candidate);
    await page.getByRole('button', { name: 'Send', exact: true }).click();
    await expect(page.getByText(candidate)).toBeVisible();
    const invite = await waitForEmail(candidate, /has requested information securely/, sent);
    expect(invite.ctaUrl).toContain('/r/');
    invitationUrl = invite.ctaUrl!;
    await page.context().close();
});

test('a candidate verifies by emailed code and reaches the response form', async ({ page }) => {
    await page.goto(invitationUrl);
    await expect(page.getByRole('heading', { name: /Secure request from/ })).toBeVisible();
    const sent = Date.now();
    await page.getByRole('button', { name: 'Send me the code' }).click();
    const mail = await waitForEmail(candidate, 'Your Recruvault verification code', sent);
    expect(mail.code).toMatch(/^\d{6}$/);
    await page.getByLabel('Enter the 6-digit code').fill(mail.code!);
    await page.getByRole('button', { name: 'Verify and continue' }).click();
    await page.waitForURL('**/respond');
    await expect(page.getByRole('heading', { name: roleTitle })).toBeVisible();

    // Submitting uploads the requested documents, which needs object storage this suite doesn't
    // run; the browser holds the form at its required fields and consent.
    await expect(page.getByLabel(/Resume/)).toHaveAttribute('required', '');
    await page.getByRole('button', { name: 'Submit securely' }).click();
    await expect(page).toHaveURL(/\/respond$/);
});

test('the owner reviews the pipeline, settings and audit trail', async ({ browser }) => {
    const page = await signIn(browser, owner.email, owner.password);
    await page.goto('/dashboard');
    await unlock(page, ownerKey);
    await expect(page.getByText(roleTitle)).toBeVisible();

    await page.goto('/dashboard/settings');
    await expect(page.getByRole('heading', { name: 'Organisation settings' })).toBeVisible();
    await expect(page.getByText(owner.email)).toBeVisible();

    await page.goto('/dashboard/audit');
    await expect(page.getByText('Hash chain intact')).toBeVisible();
    await expect(page.getByRole('cell', { name: 'request.created' })).toBeVisible();

    await page.goto('/dashboard/integrations');
    await page.getByLabel('New key name').fill('E2E agent');
    await page.getByRole('checkbox', { name: /roles:write/ }).check();
    await page.getByRole('button', { name: 'Create key' }).click();
    const revealed = page.locator('code').filter({ hasText: /^rv_/ });
    await expect(revealed).toBeVisible();
    apiKey = (await revealed.textContent())!.trim();
    await page.context().close();
});

test('the MCP server works against the live API with only the tools the key allows', async () => {
    const transport = new StdioClientTransport({
        command: process.execPath,
        args: [fileURLToPath(new URL('../../mcp/index.mjs', import.meta.url))],
        env: { ...process.env, RECRUVAULT_URL: process.env.E2E_BASE_URL!, RECRUVAULT_API_KEY: apiKey } as Record<
            string,
            string
        >,
        stderr: 'pipe',
    });
    const client = new Client({ name: 'e2e', version: '1.0.0' });
    await client.connect(transport);
    try {
        const tools = (await client.listTools()).tools.map((t) => t.name).sort();
        expect(tools).toContain('list_requests');
        expect(tools).toContain('get_recruiter_report');
        expect(tools).toContain('create_request');
        expect(tools).not.toContain('find_candidates');

        const listed = await client.callTool({ name: 'list_requests', arguments: {} });
        expect(listed.isError).toBeFalsy();
        expect(JSON.stringify(listed.content)).toContain(roleTitle);

        const report = await client.callTool({ name: 'get_recruiter_report', arguments: {} });
        expect(report.isError).toBeFalsy();
        expect(JSON.stringify(report.content)).toContain('activeRoles');
    } finally {
        await client.close();
    }
});

test('a job seeker signs up, enrols a key, and reaches every workspace page', async ({ page }) => {
    await page.goto('/sign-up?type=seeker');
    await page.getByLabel('Full name').fill(seeker.name);
    await page.getByLabel('Email').fill(seeker.email);
    await page.getByLabel('Password').fill(seeker.password);
    const sent = Date.now();
    await page.getByRole('button', { name: 'Create account' }).click();
    await page.waitForURL('**/verify-email');

    await verifyFromEmail(page, seeker.email, sent);
    await page.goto('/overview');
    await page.waitForURL(/\/vault\/enroll/);
    const key = await fillEncryptionKey(page);
    await page.getByRole('button', { name: 'Save encryption key' }).click();
    await page.waitForURL('**/overview');
    await expect(page.getByRole('heading', { name: 'Your application dashboard' })).toBeVisible();

    await page.goto('/wallet');
    await page.getByLabel('Credential').selectOption('clearance_level');
    await page.getByLabel('Value', { exact: true }).fill('nv1');
    await page.getByRole('button', { name: 'Save', exact: true }).click();
    await expect(page.locator('li').filter({ hasText: 'nv1' }).first()).toBeVisible();

    for (const [path, heading] of [
        ['/roles', 'Applications and roles'],
        ['/documents', 'Career documents'],
        ['/integrations', 'API & MCP'],
    ] as const) {
        await page.goto(path);
        await expect(page.getByRole('heading', { name: heading, level: 1 })).toBeVisible();
    }
    expect(key).toBeTruthy();
});
