import { mkdirSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

import { Client } from '@modelcontextprotocol/sdk/client/index.js';
import { StdioClientTransport } from '@modelcontextprotocol/sdk/client/stdio.js';
import { expect, test, type Browser, type Page } from '@playwright/test';
import { PDFDocument } from 'pdf-lib';

import { requestIdForTitle, setUserEmailVerified, submissionIdForRequest } from './db';
import { BOOTSTRAP_TOKEN, fillEncryptionKey, toast, waitForEmail } from './helpers';

/**
 * The product journeys end to end in a browser, ported from the TypeScript suite: setup, sign-up
 * and recovery, invitations, roles and secure links, a candidate's application with documents
 * in S3, review and sharing, API keys and MCP, retention, and erasure.
 */

test.describe.configure({ mode: 'serial' });

const AUTH = process.env.E2E_AUTH_DIR ?? '../.playwright/auth-rust';
const OWNER_STATE = `${AUTH}/owner.json`;
const REVIEWER_STATE = `${AUTH}/reviewer.json`;
const SEEKER_STATE = `${AUTH}/seeker.json`;
const vaultKeys = new Map<string, string>();

const accounts = {
    bootstrap: {
        first: 'Bailey',
        last: 'Stone',
        name: 'Bailey Stone',
        email: 'bootstrap@e2e.recruvault.test',
        password: 'E2eSecure!123',
    },
    owner: { name: 'Olivia Hart', email: 'owner@e2e.recruvault.test', password: 'E2eSecure!123' },
    reviewer: { name: 'Ravi Singh', email: 'reviewer@e2e.recruvault.test', password: 'E2eSecure!123' },
    seeker: { name: 'Jordan Lee', email: 'seeker@e2e.recruvault.test', password: 'E2eSecure!123' },
    recovery: { name: 'Morgan Chen', email: 'recovery@e2e.recruvault.test', password: 'E2eSecure!123' },
};
type Account = (typeof accounts)[keyof typeof accounts];

const organisationName = 'Acacia Talent Partners';
const roleTitle = 'Senior Systems Engineer, NV1';
let requestId = '';
let invitationUrl = '';
let submissionId = '';

// A real one-page PDF, so view-only renders can be watermarked.
let basePdf = Buffer.alloc(0);
const pdfFile = (name: string) => ({ name, mimeType: 'application/pdf', buffer: basePdf });

test.beforeAll(async () => {
    mkdirSync(AUTH, { recursive: true });
    const document = await PDFDocument.create();
    document.addPage([300, 300]).drawText('Recruvault e2e', { x: 40, y: 150 });
    basePdf = Buffer.from(await document.save({ useObjectStreams: false }));
});

async function unlockIfNeeded(page: Page, key: string) {
    if (!new URL(page.url()).pathname.startsWith('/vault/unlock')) return;
    await page.getByLabel('Encryption key', { exact: true }).fill(key);
    await page.getByRole('button', { name: 'Unlock vault' }).click();
    await page.waitForURL((url) => !url.pathname.startsWith('/vault/unlock'));
}

async function signUp(page: Page, account: Account, type: 'org' | 'seeker', next?: string) {
    await page.goto(`/sign-up?type=${type}${next ? `&next=${encodeURIComponent(next)}` : ''}`);
    await page.getByLabel('Full name').fill(account.name);
    await page.getByLabel('Email').fill(account.email);
    await page.getByLabel('Password').fill(account.password);
    const sentAfter = Date.now();
    await page.getByRole('button', { name: 'Create account' }).click();
    await expect(page.getByRole('heading', { name: 'Verify your email' })).toBeVisible();
    await expect(page.getByText(account.email, { exact: true })).toBeVisible();

    let after = sentAfter;
    if (type === 'org') {
        after = Date.now();
        await page.getByRole('button', { name: 'Resend verification email' }).click();
        await expect(toast(page)).toContainText('Open the new link');
    }
    const email = await waitForEmail(account.email, 'Verify your email: Recruvault', after);
    expect(email.ctaUrl).toBeTruthy();
    await page.goto(email.ctaUrl!);

    if (type === 'org') {
        await page.waitForURL('**/onboarding');
        return;
    }
    await page.waitForURL(/\/(vault\/enroll|overview)/);
    if (page.url().includes('/vault/enroll')) {
        vaultKeys.set(account.email, await fillEncryptionKey(page));
        await page.getByRole('button', { name: 'Save encryption key' }).click();
        await page.waitForURL('**/overview');
    }
}

async function asUser(browser: Browser, storageState: string) {
    const context = await browser.newContext({ storageState });
    const page = await context.newPage();
    return { context, page };
}

async function signIn(page: Page, account: Account, password = account.password) {
    await page.goto('/sign-in');
    await page.getByLabel('Email').fill(account.email);
    await page.getByLabel('Password').fill(password);
    await page.getByRole('button', { name: 'Sign in' }).click();
    await page.waitForURL((url) => url.pathname !== '/sign-in');
}

test('creates recruiter, reviewer, and job-seeker accounts through the UI', async ({ browser, page }) => {
    await test.step('enforce the first-install recruiter setup boundary', async () => {
        await page.goto('/setup');
        await expect(page.getByRole('heading', { name: 'Set up your recruiter workspace' })).toBeVisible();
        await page.getByLabel('First name').fill(accounts.bootstrap.first);
        await page.getByLabel('Last name').fill(accounts.bootstrap.last);
        await page.getByLabel('Work email').fill(accounts.bootstrap.email);
        await page.getByLabel('Password').fill(accounts.bootstrap.password);
        const sent = Date.now();
        await page.getByRole('button', { name: 'Create owner account' }).click();
        // Setup cannot continue until the emailed link is used, even after a refresh.
        await expect(page.getByRole('heading', { name: 'Verify your email' })).toBeVisible();
        await page.reload();
        await expect(page.getByRole('heading', { name: 'Verify your email' })).toBeVisible();
        const setupMail = await waitForEmail(accounts.bootstrap.email, 'Verify your email: Recruvault', sent);
        // A browser restart: the verification link asks the owner to sign in, then verifies.
        await page.context().clearCookies();
        await page.goto(setupMail.ctaUrl!);
        await page.waitForURL('**/sign-in**');
        await signIn(page, accounts.bootstrap);
        await page.waitForURL('**/setup');
        await expect(page.getByText('step 3 of 3')).toBeVisible();
        await page.getByLabel('Organisation name').fill('E2E Platform Bootstrap');
        await page.getByLabel('Bootstrap token').fill('not-the-bootstrap-token-for-this-install');
        vaultKeys.set(accounts.bootstrap.email, await fillEncryptionKey(page));
        await page.getByRole('button', { name: 'Create workspace' }).click();
        await expect(toast(page)).toContainText(/bootstrap token/i);
        await page.getByLabel('Bootstrap token').fill(BOOTSTRAP_TOKEN);
        await page.getByRole('button', { name: 'Create workspace' }).click();
        await page.waitForURL('**/dashboard');
        await expect(
            page.getByRole('complementary').getByText('E2E Platform Bootstrap', { exact: true }),
        ).toBeVisible();
        await page.getByRole('complementary').getByRole('button', { name: 'Sign out' }).click();
        await page.waitForURL((url) => url.pathname !== '/dashboard');

        await page.goto('/setup');
        await page.waitForURL('**/sign-in');
    });

    await test.step('show public pages and friendly errors', async () => {
        await page.goto('/');
        await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
        await page.goto('/sign-in');
        await page.getByLabel('Email').fill('missing@e2e.recruvault.test');
        await page.getByLabel('Password').fill('wrong-password');
        await page.getByRole('button', { name: 'Sign in' }).click();
        await expect(page.getByText(/credentials|email and password/i).first()).toBeVisible();
        await page.goto('/sign-up?type=seeker');
        await expect(page.getByRole('heading', { name: 'Create your account' })).toBeVisible();
    });

    await test.step('reset a forgotten password through the emailed link', async () => {
        const recoveryContext = await browser.newContext();
        const recoveryPage = await recoveryContext.newPage();
        await signUp(recoveryPage, accounts.recovery, 'seeker');
        await recoveryContext.close();

        const resetContext = await browser.newContext();
        const resetPage = await resetContext.newPage();
        await resetPage.goto('/forgot-password');
        await resetPage.getByLabel('Email').fill(accounts.recovery.email);
        const sentAfter = Date.now();
        await resetPage.getByRole('button', { name: /reset link/i }).click();
        await expect(resetPage.getByRole('heading', { name: 'Check your email' })).toBeVisible();
        const resetEmail = await waitForEmail(accounts.recovery.email, 'Reset your Recruvault password', sentAfter);
        await resetPage.goto(resetEmail.ctaUrl!);
        await expect(resetPage.getByRole('heading', { name: 'Choose a new password' })).toBeVisible();
        await resetPage.getByLabel('New password', { exact: true }).fill('UpdatedSecure!456');
        await resetPage.getByLabel('Confirm new password').fill('UpdatedSecure!456');
        await resetPage.getByRole('button', { name: /password/i }).click();
        await resetPage.waitForURL('**/sign-in**');

        await resetPage.getByLabel('Email').fill(accounts.recovery.email);
        await resetPage.getByLabel('Password').fill('UpdatedSecure!456');
        await resetPage.getByRole('button', { name: 'Sign in' }).click();
        await resetPage.waitForURL('**/vault/unlock**');
        await unlockIfNeeded(resetPage, vaultKeys.get(accounts.recovery.email)!);
        await expect(resetPage.getByRole('heading', { name: 'Your application dashboard' })).toBeVisible();
        await resetContext.close();
    });

    await test.step('create the organisation owner and workspace', async () => {
        await signUp(page, accounts.owner, 'org');
        await page.getByLabel('Organisation name').fill(organisationName);
        vaultKeys.set(accounts.owner.email, await fillEncryptionKey(page));
        await page.getByRole('button', { name: 'Create organisation' }).click();
        await page.waitForURL('**/dashboard');
        await expect(page.getByRole('heading', { name: 'Placement dashboard' })).toBeVisible();
        await page.context().storageState({ path: OWNER_STATE });
    });

    await test.step('create the job-seeker account', async () => {
        const seekerContext = await browser.newContext();
        const seekerPage = await seekerContext.newPage();
        await signUp(seekerPage, accounts.seeker, 'seeker');
        await expect(seekerPage.getByRole('heading', { name: 'Your application dashboard' })).toBeVisible();
        await seekerContext.storageState({ path: SEEKER_STATE });
        await seekerContext.close();
    });

    await test.step('invite the reviewer through organisation settings', async () => {
        await page.goto('/dashboard/settings');
        await page.getByLabel('Invite by email').fill(accounts.reviewer.email);
        await page.getByLabel('Role', { exact: true }).selectOption('reviewer');
        const invitedAfter = Date.now();
        await page.getByRole('button', { name: 'Send invitation' }).click();
        await expect(toast(page)).toContainText('Invitation sent');
        const invitation = await waitForEmail(
            accounts.reviewer.email,
            `Join ${organisationName} on Recruvault`,
            invitedAfter,
        );
        expect(invitation.ctaUrl).toContain('/invite/');
        await page.reload();
        await expect(page.getByText(accounts.reviewer.email)).toBeVisible();

        // A signed-out invitee creates an account from the link and returns to it.
        const reviewerContext = await browser.newContext();
        const reviewerPage = await reviewerContext.newPage();
        await reviewerPage.goto(invitation.ctaUrl!);
        await expect(reviewerPage.getByRole('heading', { name: `Join ${organisationName}` })).toBeVisible();
        await reviewerPage.getByRole('link', { name: 'Create an account' }).click();
        await reviewerPage.getByLabel('Full name').fill(accounts.reviewer.name);
        await reviewerPage.getByLabel('Email').fill(accounts.reviewer.email);
        await reviewerPage.getByLabel('Password').fill(accounts.reviewer.password);
        const signedUpAfter = Date.now();
        await reviewerPage.getByRole('button', { name: 'Create account' }).click();
        await expect(reviewerPage.getByRole('heading', { name: 'Verify your email' })).toBeVisible();
        const verification = await waitForEmail(
            accounts.reviewer.email,
            'Verify your email: Recruvault',
            signedUpAfter,
        );
        await reviewerPage.goto(verification.ctaUrl!);
        await reviewerPage.waitForURL('**/invite/**');
        await reviewerPage.getByLabel('Your account password').fill(accounts.reviewer.password);
        await reviewerPage.getByRole('button', { name: `Accept and join ${organisationName}` }).click();
        await reviewerPage.waitForURL('**/vault/unlock**');
        await unlockIfNeeded(reviewerPage, vaultKeys.get(accounts.owner.email)!);
        await reviewerPage.goto('/dashboard');
        await expect(reviewerPage.getByRole('heading', { name: 'Shared with me' })).toBeVisible();
        await reviewerContext.storageState({ path: REVIEWER_STATE });
        await reviewerContext.close();

        // The link works once.
        const reuseContext = await browser.newContext();
        const reusePage = await reuseContext.newPage();
        await reusePage.goto(invitation.ctaUrl!);
        await expect(reusePage.getByRole('heading', { name: 'Invitation already used' })).toBeVisible();
        await reuseContext.close();
    });
});

test('creates a role and enforces recruiter-only permissions', async ({ browser }) => {
    const { context, page } = await asUser(browser, OWNER_STATE);

    await test.step('create a role with the four supported requirements', async () => {
        await page.goto('/dashboard/requests/new');
        await unlockIfNeeded(page, vaultKeys.get(accounts.owner.email)!);
        await expect(page.getByText('Citizenship', { exact: true })).toHaveCount(0);
        await expect(page.getByLabel(/Resume \/ CV/)).toBeChecked();
        await expect(page.getByLabel(/Cover letter \/ suitability statement/)).toBeChecked();

        await page.getByLabel('Title').fill(roleTitle);
        await page
            .getByLabel('Description (shown to the candidate)')
            .fill('Lead secure systems delivery for a major Australian government program.');
        await page.getByLabel('Skills and keywords').fill('Azure, TypeScript, systems engineering');
        await page.getByLabel('Location').fill('Canberra, ACT');
        await page.getByLabel('Employment type').selectOption('contract');
        await page.getByLabel('Work arrangement').selectOption('hybrid');
        await page.getByLabel('Salary or rate period').selectOption('daily');
        await page.getByLabel('Minimum salary or rate').fill('1500');
        await page.getByLabel('Maximum salary or rate').fill('1200');
        await page.getByLabel(/Security clearance level/).check();
        await page.getByLabel(/Security clearance ID/).check();
        await page.getByLabel('Link expiry').fill('2027-12-31');
        await page.getByLabel(/List this role/).check();
        await page.getByLabel(/Save as a template/).check();
        await page.getByRole('button', { name: 'Create role' }).click();
        await expect(toast(page)).toContainText(/salary or rate/i);
        await page.getByLabel('Minimum salary or rate').fill('1200');
        await page.getByLabel('Maximum salary or rate').fill('1400');
        await page.getByRole('button', { name: 'Create role' }).click();
        await page.waitForURL(/\/dashboard\/requests\/[0-9a-f-]+$/);
        requestId = await requestIdForTitle(roleTitle);
        await expect(page.getByText('Security clearance ID', { exact: true })).toBeVisible();
        await expect(page.getByText('Cover letter / suitability statement', { exact: true })).toBeVisible();

        await page.goto('/dashboard/job-alerts');
        await page.getByLabel('Send automated matched-role emails').check();
        await page.getByLabel('Minimum role-skill match').selectOption('50');
        await page.getByRole('button', { name: 'Save alert settings' }).click();
        await expect(toast(page)).toContainText('Matched role alert settings saved');

        await page.goto('/dashboard/requests/new');
        const template = page.getByRole('link', { name: roleTitle, exact: true });
        await expect(template).toBeVisible();
        await template.click();
        await expect(page.getByLabel('Title')).toHaveValue(roleTitle);
        await page.getByRole('button', { name: `Delete template ${roleTitle}` }).click();
        await expect(toast(page)).toContainText('Template deleted');

        await page.goto(`/dashboard/requests/${requestId}`);
        await page.getByLabel('Candidate email').fill('not-an-email');
        await page.getByRole('button', { name: 'Send', exact: true }).click();
        expect(
            await page.getByLabel('Candidate email').evaluate((element: HTMLInputElement) => element.checkValidity()),
        ).toBe(false);

        await page.getByLabel('Candidate email').fill(accounts.seeker.email);
        const inviteSentAfter = Date.now();
        await page.getByRole('button', { name: 'Send', exact: true }).click();
        await expect(toast(page)).toContainText('secure link is on its way');
        const invitation = await waitForEmail(
            accounts.seeker.email,
            `${organisationName} has requested information securely — ${roleTitle}`,
            inviteSentAfter,
        );
        invitationUrl = invitation.ctaUrl!;
        await expect(async () => {
            await page.reload();
            await expect(
                page.getByRole('listitem').filter({ hasText: accounts.seeker.email }).getByText('sent'),
            ).toBeVisible();
        }).toPass();

        const revokedEmail = 'revoked@e2e.recruvault.test';
        await page.getByLabel('Candidate email').fill(revokedEmail);
        const revokedSentAfter = Date.now();
        await page.getByRole('button', { name: 'Send', exact: true }).click();
        const revokedInvitation = await waitForEmail(
            revokedEmail,
            `${organisationName} has requested information securely — ${roleTitle}`,
            revokedSentAfter,
        );
        await page.reload();
        await page
            .getByRole('listitem')
            .filter({ hasText: revokedEmail })
            .getByRole('button', { name: 'Revoke' })
            .click();
        await page.getByRole('dialog').getByRole('button', { name: 'Revoke link' }).click();
        await expect(toast(page)).toContainText('Secure link revoked');
        const revokedContext = await browser.newContext();
        const revokedPage = await revokedContext.newPage();
        await revokedPage.goto(revokedInvitation.ctaUrl!);
        await expect(revokedPage.getByRole('heading', { name: 'This link is no longer active' })).toBeVisible();
        await revokedContext.close();
    });

    await test.step('prevent a reviewer from creating or administering roles', async () => {
        await setUserEmailVerified(accounts.reviewer.email, false);
        const reviewer = await asUser(browser, REVIEWER_STATE);
        await reviewer.page.goto('/dashboard');
        await expect(reviewer.page.getByRole('heading', { name: 'Verify your email' })).toBeVisible();
        await expect(reviewer.page.getByRole('button', { name: 'Resend verification email' })).toBeVisible();
        await setUserEmailVerified(accounts.reviewer.email, true);

        await reviewer.page.goto('/dashboard/requests/new');
        await unlockIfNeeded(reviewer.page, vaultKeys.get(accounts.owner.email)!);
        await reviewer.page.goto('/dashboard/requests/new');
        await expect(reviewer.page.getByRole('heading', { name: "You can't view this" })).toBeVisible();

        await reviewer.page.goto('/dashboard');
        await expect(reviewer.page.getByRole('link', { name: 'New role' })).toHaveCount(0);
        for (const route of [
            '/dashboard/settings',
            '/dashboard/integrations',
            '/dashboard/job-alerts',
            '/dashboard/audit',
        ]) {
            await reviewer.page.goto(route);
            await expect(reviewer.page.getByRole('heading', { name: "You can't view this" })).toBeVisible();
        }
        await reviewer.context.close();
    });

    await context.close();
});

test('job seeker manages documents, profile, saved roles, and an application', async ({ browser }) => {
    const { context, page } = await asUser(browser, SEEKER_STATE);

    await test.step('create and delete reusable career documents', async () => {
        await page.goto('/documents');
        await unlockIfNeeded(page, vaultKeys.get(accounts.seeker.email)!);
        await expect(page.getByLabel('Document type').locator('option')).toHaveText([
            'Resume / CV',
            'Cover letter / suitability statement',
        ]);
        await page.getByLabel('Document type').selectOption('resume');
        await page.getByLabel(/PDF, Word, or image/).setInputFiles({
            name: 'not-a-resume.txt',
            mimeType: 'text/plain',
            buffer: Buffer.from('This is not a supported career document.'),
        });
        await page.getByRole('button', { name: 'Upload' }).click();
        await expect(toast(page)).toContainText(/PDF|Word/);
        await page.getByLabel(/PDF, Word, or image/).setInputFiles(pdfFile('Jordan-Lee-Resume.pdf'));
        await page.getByRole('button', { name: 'Upload' }).click();
        await expect(toast(page)).toContainText('Uploaded');
        await expect(
            page.getByRole('listitem').filter({ hasText: 'Jordan-Lee-Resume.pdf' }).getByText('clean'),
        ).toBeVisible();

        await page.getByLabel('Document type').selectOption('cover_letter');
        await page.getByLabel(/PDF, Word, or image/).setInputFiles(pdfFile('Acacia-Cover-Letter.pdf'));
        await page.getByRole('button', { name: 'Upload' }).click();
        await expect(toast(page)).toContainText('Uploaded');

        const coverLetter = page.getByRole('listitem').filter({ hasText: 'Acacia-Cover-Letter.pdf' });
        await coverLetter.getByRole('button', { name: 'Delete' }).click();
        // Cancel first: nothing is deleted.
        const confirmDelete = page.getByRole('dialog');
        await expect(confirmDelete).toContainText('cannot be undone');
        await confirmDelete.getByRole('button', { name: 'Cancel' }).click();
        await expect(page.getByText('Acacia-Cover-Letter.pdf')).toBeVisible();
        await coverLetter.getByRole('button', { name: 'Delete' }).click();
        await confirmDelete.getByRole('button', { name: 'Delete document' }).click();
        await expect(toast(page)).toContainText('Document deleted');
        await expect(page.getByText('Acacia-Cover-Letter.pdf')).toHaveCount(0);

        // The stored resume opens, decrypted, for its owner.
        const view = await page.request.get(
            (await page
                .getByRole('listitem')
                .filter({ hasText: 'Jordan-Lee-Resume.pdf' })
                .getByRole('link', { name: 'View' })
                .getAttribute('href'))!,
        );
        expect(view.status()).toBe(200);
        expect((await view.body()).toString('latin1')).toContain('%PDF-1.7');
    });

    await test.step('update reusable credentials and recruiter discovery', async () => {
        await page.goto('/wallet');
        await expect(page.getByLabel('Citizenship')).toHaveCount(0);
        await page.getByLabel('Credential').selectOption('clearance_id');
        await page.getByLabel('Value', { exact: true }).fill('AGSVA-CL-2048');
        await page.getByRole('button', { name: 'Save', exact: true }).click();
        await expect(toast(page)).toContainText('Credential saved');

        await page.getByLabel('Credential').selectOption('clearance_level');
        await page.getByLabel('Value', { exact: true }).fill('NV1');
        await page.getByRole('button', { name: 'Save', exact: true }).click();
        await expect(toast(page)).toContainText('Credential saved');
        const clearanceLevel = page.getByRole('listitem').filter({ hasText: 'Security clearance level' });
        await clearanceLevel.getByRole('button', { name: 'Delete' }).click();
        await page.getByRole('dialog').getByRole('button', { name: 'Delete credential' }).click();
        await expect(toast(page)).toContainText('Credential deleted');
        await expect(clearanceLevel).toHaveCount(0);

        await page.getByLabel('Discoverable by recruiters').check();
        await page.getByLabel('Clearance level').selectOption('nv1');
        await page.getByLabel('General location').fill('Canberra, ACT');
        await page.getByLabel(/^Skills/).fill('systems engineering, AWS, ISM');
        await page.getByRole('button', { name: 'Save discovery profile' }).click();
        await expect(toast(page)).toContainText('Discovery profile saved');
    });

    await test.step('subscribe to alerts, then save and filter roles', async () => {
        await page.goto('/roles');
        await expect(page.getByText(roleTitle, { exact: true }).first()).toBeVisible();
        await page.getByLabel('Email me when a listed role matches').check();
        await page.getByLabel('Skills and interests').fill('Azure, TypeScript');
        const alertSentAfter = Date.now();
        await page.getByRole('button', { name: 'Save alert preferences' }).click();
        await expect(toast(page)).toContainText('Job alert preferences saved');
        const matchEmail = await waitForEmail(
            accounts.seeker.email,
            `New role matching your job alerts — ${roleTitle}`,
            alertSentAfter,
        );
        expect(matchEmail.ctaUrl).toContain('/roles');
        await expect(async () => {
            await page.reload();
            await expect(page.getByText(/alert match/).first()).toBeVisible();
        }).toPass();

        await page.getByRole('button', { name: 'Save role' }).first().click();
        await expect(toast(page)).toContainText('Role saved');
        await page.getByRole('button', { name: 'Saved' }).first().click();
        await expect(toast(page)).toContainText('removed from saved');
        await page.getByRole('button', { name: 'Save role' }).first().click();
        await expect(toast(page)).toContainText('Role saved');

        await page.getByLabel('Keyword').fill('systems');
        await page.getByLabel('Location', { exact: true }).selectOption('Canberra, ACT');
        await page.getByLabel('Employment').selectOption('contract');
        await page.getByLabel('Minimum salary/rate').fill('1300');
        await page.getByLabel('Sort by').selectOption('salary');
        await page.getByRole('button', { name: 'Apply filters' }).click();
        await expect(page.getByText('1 result', { exact: true })).toBeVisible();
        await expect(page.getByText(/\$1,200–\$1,400 per day/).first()).toBeVisible();
    });

    await test.step('complete the emailed code and submit the application with documents', async () => {
        await page.goto(invitationUrl);
        await expect(page.getByRole('heading', { name: new RegExp(organisationName) })).toBeVisible();
        const otpSentAfter = Date.now();
        await page.getByRole('button', { name: 'Send me the code' }).click();
        const otpEmail = await waitForEmail(accounts.seeker.email, 'Your Recruvault verification code', otpSentAfter);
        expect(otpEmail.code).toMatch(/^\d{6}$/);
        await page.getByLabel('Enter the 6-digit code').fill(otpEmail.code === '000000' ? '111111' : '000000');
        await page.getByRole('button', { name: 'Verify and continue' }).click();
        await expect(toast(page)).toContainText(/code/i);
        await page.getByLabel('Enter the 6-digit code').fill(otpEmail.code!);
        await page.getByRole('button', { name: 'Verify and continue' }).click();
        await page.waitForURL('**/r/*/respond');
        await expect(page.getByRole('heading', { name: roleTitle })).toBeVisible();

        await page.getByLabel(/Security clearance level/).selectOption('nv1');
        await page.getByLabel(/Security clearance ID/).fill('AGSVA-CL-2048');
        await page.getByRole('button', { name: 'Save draft and finish later' }).click();
        await expect(toast(page)).toContainText('Draft saved');
        await page.reload();
        await expect(page.getByLabel(/Security clearance level/)).toHaveValue('nv1');
        await expect(page.getByLabel(/Security clearance ID/)).toHaveValue('AGSVA-CL-2048');
        await page.getByLabel(/Resume \/ CV/).setInputFiles(pdfFile('Jordan-Lee-Resume.pdf'));
        await page
            .getByLabel(/Cover letter \/ suitability statement/)
            .setInputFiles(pdfFile('Acacia-Suitability-Statement.pdf'));
        await page.getByLabel(/I consent to/).check();
        await page.getByRole('button', { name: 'Submit securely' }).click();
        await page.waitForURL('**/r/*/done');
        await expect(page.getByRole('heading', { name: 'Submitted securely' })).toBeVisible();
        submissionId = await submissionIdForRequest(requestId);

        const consumedContext = await browser.newContext();
        const consumedPage = await consumedContext.newPage();
        await consumedPage.goto(invitationUrl);
        await expect(consumedPage.getByRole('heading', { name: 'Already completed' })).toBeVisible();
        await consumedContext.close();
    });

    await test.step('show the submitted application in the seeker workspace', async () => {
        await page.goto('/overview');
        await expect(page.getByText(roleTitle, { exact: true }).first()).toBeVisible();
        await page.goto('/roles');
        await expect(page.getByText('Application received', { exact: true }).first()).toBeVisible();
    });

    await test.step('use a job-seeker API key and keep recruiter data inaccessible', async () => {
        await page.goto('/integrations');
        await expect(page.getByRole('heading', { name: 'API & MCP' })).toBeVisible();
        await page.getByLabel('New key name').fill('E2E job-seeker MCP');
        await page.getByRole('checkbox', { name: /profile:write/ }).check();
        await page.getByLabel('Current password').fill(accounts.seeker.password);
        await page.getByRole('button', { name: 'Create key' }).click();
        await expect(page.getByText('Copy your key now')).toBeVisible();
        const key = (await page.locator('code').filter({ hasText: /^rv_/ }).first().innerText()).trim();
        const headers = { Authorization: `Bearer ${key}` };

        const applications = await page.request.get('/api/v1/me/applications', { headers });
        expect(applications.ok()).toBe(true);
        expect((await applications.json()).applications).toHaveLength(1);
        const profileUpdate = await page.request.patch('/api/v1/me/profile', {
            headers,
            data: {
                discoverable: true,
                clearanceLevel: 'nv1',
                skills: ['systems engineering', 'AWS', 'ISM'],
                location: 'Canberra, ACT',
            },
        });
        expect(profileUpdate.ok()).toBe(true);
        expect((await page.request.get('/api/v1/requests', { headers })).status()).toBe(401);

        await page.getByRole('button', { name: 'Revoke' }).click();
        await page.getByRole('dialog').getByRole('button', { name: 'Revoke key' }).click();
        await expect(toast(page)).toContainText('API key revoked');
        expect((await page.request.get('/api/v1/me/applications', { headers })).status()).toBe(401);
    });

    await context.close();
});

test('recruiter progresses and shares an application while reviewer stays read-only', async ({ browser }) => {
    const owner = await asUser(browser, OWNER_STATE);

    await test.step('progress the candidate through every placement stage', async () => {
        await owner.page.goto(`/dashboard/requests/${requestId}/submissions/${submissionId}`);
        await unlockIfNeeded(owner.page, vaultKeys.get(accounts.owner.email)!);
        await expect(owner.page.getByRole('heading', { name: `Submission: ${roleTitle}` })).toBeVisible();
        await expect(owner.page.getByText('AGSVA-CL-2048', { exact: true })).toBeVisible();

        // The candidate's documents were stored encrypted in S3 and decrypt for review.
        const documentLink = owner.page.getByRole('link', { name: 'View in browser' }).first();
        const documentResponse = await owner.page.request.get((await documentLink.getAttribute('href'))!);
        expect(documentResponse.status()).toBe(200);
        expect(documentResponse.headers()['content-type']).toContain('application/pdf');

        for (const [value, label] of [
            ['under_review', 'Under review'],
            ['follow_up', 'More information needed'],
            ['received', 'Application received'],
            ['shortlisted', 'Shortlisted'],
            ['interview', 'Interview'],
            ['offer', 'Offer'],
            ['accepted', 'Offer accepted'],
            ['declined', 'Not progressing'],
            ['placed', 'Placed'],
            ['withdrawn', 'Withdrawn'],
        ] as const) {
            await owner.page.getByLabel('Set status').selectOption(value);
            await owner.page.getByRole('button', { name: 'Update' }).click();
            await expect(toast(owner.page)).toContainText('Application stage updated');
            await expect(owner.page.getByText(label, { exact: true }).first()).toBeVisible();
        }
        // Withdrawal is final: the pipeline cannot pull the application back.
        await owner.page.getByLabel('Set status').selectOption('placed');
        await owner.page.getByRole('button', { name: 'Update' }).click();
        await expect(
            owner.page
                .getByRole('alert')
                .filter({ hasText: /withdrawn/i })
                .first(),
        ).toBeVisible();

        await owner.page
            .getByLabel('Share with reviewer')
            .selectOption({ label: `${accounts.reviewer.name} (${accounts.reviewer.email})` });
        await owner.page.getByRole('button', { name: 'Share', exact: true }).click();
        await expect(toast(owner.page)).toContainText('shared with the reviewer');
        await owner.page.reload();
        await expect(
            owner.page.getByRole('button', { name: `Remove access for ${accounts.reviewer.email}` }),
        ).toBeVisible();
    });

    await test.step('show placement on the dashboard and audit trail', async () => {
        await owner.page.goto('/dashboard');
        await expect(owner.page.getByText('Placements', { exact: true })).toBeVisible();
        await owner.page.goto('/dashboard/audit');
        await expect(owner.page.getByRole('heading', { name: 'Audit trail' })).toBeVisible();
        await expect(owner.page.getByText('Hash chain intact')).toBeVisible();
    });

    await test.step('allow shared read-only access and block reviewer administration', async () => {
        const reviewer = await asUser(browser, REVIEWER_STATE);
        await reviewer.page.goto('/dashboard');
        await unlockIfNeeded(reviewer.page, vaultKeys.get(accounts.owner.email)!);
        await reviewer.page
            .getByRole('link', { name: new RegExp(roleTitle) })
            .first()
            .click();
        await reviewer.page.waitForURL(`**/dashboard/requests/${requestId}/submissions/${submissionId}`);
        await expect(reviewer.page.getByText('AGSVA-CL-2048', { exact: true })).toBeVisible();
        await expect(reviewer.page.getByLabel('Set status')).toHaveCount(0);

        await reviewer.page.goto('/dashboard/settings');
        await expect(reviewer.page.getByRole('heading', { name: "You can't view this" })).toBeVisible();
        await reviewer.page.goto(`/dashboard/requests/${requestId}`);
        await expect(reviewer.page.getByLabel('Candidate email')).toHaveCount(0);
        await reviewer.context.close();
    });

    await test.step('exercise role, API key, MCP, and member controls', async () => {
        await owner.page.goto(`/dashboard/requests/${requestId}`);
        for (const status of ['closing_soon', 'closed', 'archived', 'open'] as const) {
            await owner.page.getByLabel('Status').selectOption(status);
            await owner.page.getByRole('button', { name: 'Update' }).click();
            await expect(toast(owner.page)).toContainText('Role status updated');
            await expect(owner.page.getByLabel('Status')).toHaveValue(status);
        }

        await owner.page.goto('/dashboard/integrations');
        await owner.page.getByLabel('New key name').fill('E2E automation');
        await owner.page.getByLabel('Current password').fill(accounts.owner.password);
        await owner.page.getByRole('button', { name: 'Create key' }).click();
        await expect(owner.page.getByText('Copy your key now')).toBeVisible();
        const key = (await owner.page.locator('code').filter({ hasText: /^rv_/ }).first().innerText()).trim();
        const headers = { Authorization: `Bearer ${key}` };
        const roles = await owner.page.request.get('/api/v1/requests', { headers });
        expect(roles.ok()).toBe(true);
        expect((await roles.json()).requests).toHaveLength(1);
        const report = await (await owner.page.request.get('/api/v1/reports/recruiter', { headers })).json();
        expect(report.summary.totalApplications).toBe(1);
        expect(report.rolePipeline).toHaveLength(1);
        expect((await owner.page.request.get('/api/v1/me/applications', { headers })).status()).toBe(401);

        // The MCP server, over stdio, against this live API with this key.
        const transport = new StdioClientTransport({
            command: process.execPath,
            args: [fileURLToPath(new URL('../../mcp/index.mjs', import.meta.url))],
            env: {
                ...(process.env as Record<string, string>),
                RECRUVAULT_URL: process.env.E2E_BASE_URL!,
                RECRUVAULT_API_KEY: key,
            },
            stderr: 'pipe',
        });
        const mcp = new Client({ name: 'e2e', version: '1.0.0' });
        await mcp.connect(transport);
        try {
            const tools = (await mcp.listTools()).tools.map((tool) => tool.name);
            expect(tools).toEqual(expect.arrayContaining(['list_requests', 'get_recruiter_report']));
            expect(tools).not.toContain('create_request');
            const listed = await mcp.callTool({ name: 'list_requests', arguments: {} });
            expect(listed.isError).toBeFalsy();
            expect(JSON.stringify(listed.content)).toContain(roleTitle);
        } finally {
            await mcp.close();
        }

        await owner.page.getByRole('button', { name: 'Revoke' }).first().click();
        await owner.page.getByRole('dialog').getByRole('button', { name: 'Revoke key' }).click();
        await expect(toast(owner.page)).toContainText('API key revoked');
        expect((await owner.page.request.get('/api/v1/requests', { headers })).status()).toBe(401);

        await owner.page.goto('/dashboard/settings');
        await owner.page.getByLabel('Retention: purge submissions this many days after submission').fill('120');
        await owner.page.getByLabel(/Purge after the role closes/).check();
        await owner.page.getByLabel('Email sender display name').fill('Acacia Hiring Team');
        await owner.page.getByRole('button', { name: 'Save settings' }).click();
        await expect(toast(owner.page)).toContainText('Settings saved');
        await owner.page.reload();
        await expect(owner.page.getByLabel('Retention: purge submissions this many days after submission')).toHaveValue(
            '120',
        );
        await expect(owner.page.getByLabel(/Purge after the role closes/)).toBeChecked();
        await expect(owner.page.getByLabel('Email sender display name')).toHaveValue('Acacia Hiring Team');

        const member = owner.page.getByRole('listitem').filter({ hasText: accounts.reviewer.email });
        await member.getByLabel(`Role for ${accounts.reviewer.email}`).selectOption('recruiter');
        await member.getByRole('button', { name: 'Change' }).click();
        await expect(toast(owner.page)).toContainText('Role updated');
        await member.getByRole('button', { name: 'Remove' }).click();
        await owner.page.getByRole('dialog').getByRole('button', { name: 'Remove member' }).click();
        await expect(toast(owner.page)).toContainText('Member removed');
    });

    await test.step('render the dashboards on a phone', async () => {
        for (const [state, path, heading] of [
            [OWNER_STATE, '/dashboard', 'Placement dashboard'],
            [SEEKER_STATE, '/overview', 'Your application dashboard'],
        ] as const) {
            const mobile = await browser.newContext({
                storageState: state,
                viewport: { width: 390, height: 844 },
                isMobile: true,
            });
            const page = await mobile.newPage();
            await page.goto(path);
            await expect(page.getByRole('heading', { name: heading })).toBeVisible();
            await mobile.close();
        }
    });

    await test.step('crypto-shred the application through the recruiter UI', async () => {
        await owner.page.goto(`/dashboard/requests/${requestId}/submissions/${submissionId}`);
        await owner.page.getByRole('button', { name: 'Delete (crypto-shred)' }).click();
        await owner.page.getByRole('dialog').getByRole('button', { name: 'Delete permanently' }).click();
        await expect(toast(owner.page)).toContainText('Application data deleted');
        await expect(owner.page.getByText(/data was purged/i)).toBeVisible();
        await owner.page.goto(`/dashboard/requests/${requestId}`);
        await expect(owner.page.getByRole('link', { name: /Purged submission/ })).toBeVisible();
    });

    await test.step('validate and complete job-seeker erasure through the UI', async () => {
        const seeker = await asUser(browser, SEEKER_STATE);
        await seeker.page.goto('/wallet');
        await seeker.page.getByLabel('Type DELETE to confirm').fill('delete');
        await seeker.page.getByRole('button', { name: 'Delete my account' }).click();
        await expect(toast(seeker.page)).toContainText('Type "DELETE" to confirm erasure');

        await seeker.page.getByLabel('Type DELETE to confirm').fill('DELETE');
        const erasureSentAfter = Date.now();
        await seeker.page.getByRole('button', { name: 'Delete my account' }).click();
        await waitForEmail(accounts.seeker.email, /deleted/i, erasureSentAfter);
        await expect(seeker.page.getByRole('heading', { name: 'Your account has been deleted' })).toBeVisible();
        await seeker.page.goto('/overview');
        await expect(seeker.page).not.toHaveURL(/\/overview/);
        await seeker.context.close();
    });

    await owner.context.close();
});
