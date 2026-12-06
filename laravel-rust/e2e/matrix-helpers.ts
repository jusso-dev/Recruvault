import { randomBytes } from 'node:crypto';

import { expect, request, type APIRequestContext, type APIResponse } from '@playwright/test';

import { resetRateLimits } from './db';
import { waitForEmail } from './helpers';

/**
 * Direct-request helpers for the security matrix. Every call goes over HTTP to the running app
 * with a real session cookie, API key, or link session, never through the UI. In the Rust app
 * each TypeScript Server Action is an ordinary route, so a principal's client posts the form the
 * page would, with the CSRF token a browser holds. Values are synthetic and never logged.
 */

export const BASE_URL = process.env.E2E_BASE_URL!;
export const PASSWORD = 'E2eMatrix!' + 'Secure-123';
export const SESSION_COOKIE = 'recruvault_session';

export function newCustomerKey() {
    return randomBytes(32).toString('base64url');
}

export async function newClient(extraHTTPHeaders: Record<string, string> = {}) {
    return request.newContext({ baseURL: BASE_URL, extraHTTPHeaders, timeout: 60_000 });
}

/** A client that presents exactly this Cookie header and nothing else. */
export async function clientWithCookie(cookieHeader: string) {
    return newClient({ cookie: cookieHeader });
}

export async function cookies(client: APIRequestContext) {
    return (await client.storageState()).cookies;
}

export async function cookieHeaderOf(client: APIRequestContext) {
    return (await cookies(client)).map((c) => `${c.name}=${c.value}`).join('; ');
}

/** The XSRF token Laravel sets for JavaScript; fetched first when this client has none yet. */
async function xsrf(client: APIRequestContext) {
    let token = (await cookies(client)).find((c) => c.name === 'XSRF-TOKEN')?.value;
    if (!token) {
        await client.get('/sign-in', { maxRedirects: 0 });
        token = (await cookies(client)).find((c) => c.name === 'XSRF-TOKEN')?.value;
    }
    return token ? decodeURIComponent(token) : '';
}

export type Method = 'post' | 'put' | 'patch' | 'delete';
export type FieldValue = string | { name: string; mimeType: string; buffer: Buffer };
export type Form = Record<string, FieldValue | readonly FieldValue[]>;

export interface Outcome {
    status: number;
    /** Where a redirect points, path only. */
    location: string;
    body: string;
}

function hasFile(form: Form) {
    return Object.values(form).some((value) =>
        (Array.isArray(value) ? value : [value]).some((item) => typeof item !== 'string'),
    );
}

/**
 * Submits a form as the Inertia page does: same-origin XSRF header, JSON for key forms (`json`),
 * multipart when a file is attached, and form encoding otherwise. Redirects are not followed so
 * the matrix sees the decision itself.
 */
export async function submit(
    client: APIRequestContext,
    method: Method,
    path: string,
    form: Form = {},
    options: { json?: boolean; headers?: Record<string, string> } = {},
): Promise<Outcome> {
    // Forms post from a page; Redirect::back() returns there, as it would for a browser.
    const headers = {
        'X-XSRF-TOKEN': await xsrf(client),
        Accept: 'text/html, application/xhtml+xml',
        Referer: `${BASE_URL}/form`,
        ...options.headers,
    };
    let response: APIResponse;
    if (options.json) {
        // Key forms post JSON with fetch, as KeyForm does, so secrets never become old input.
        response = await client.fetch(path, {
            method,
            headers: { ...headers, Accept: 'application/json', 'Content-Type': 'application/json' },
            data: JSON.stringify(form),
            maxRedirects: 0,
        });
    } else if (hasFile(form)) {
        const multipart = new FormData();
        for (const [name, value] of Object.entries(form)) {
            for (const item of Array.isArray(value) ? value : [value]) {
                if (typeof item === 'string') multipart.append(name, item);
                else
                    multipart.append(name, new Blob([new Uint8Array(item.buffer)], { type: item.mimeType }), item.name);
            }
        }
        response = await client.fetch(path, { method, headers, multipart, maxRedirects: 0 });
    } else {
        const body = new URLSearchParams();
        for (const [name, value] of Object.entries(form)) {
            for (const item of Array.isArray(value) ? value : [value]) body.append(name, item as string);
        }
        response = await client.fetch(path, {
            method,
            headers: { ...headers, 'Content-Type': 'application/x-www-form-urlencoded' },
            data: body.toString(),
            maxRedirects: 0,
        });
    }
    const location = response.headers()['location'] ?? '';
    return {
        status: response.status(),
        location: location ? new URL(location, BASE_URL).pathname : '',
        body: await response.text(),
    };
}

/**
 * Whether the app carried out the action. Success is a redirect back with no `action_error` and
 * no sign-in, unlock, or verification bounce; anything else (4xx, a redirect to a guard page, or a
 * reason flashed back) is a refusal.
 */
export async function succeeded(client: APIRequestContext, outcome: Outcome, expectedLocation?: string) {
    if (outcome.status >= 400 || outcome.status < 300) return false;
    if (expectedLocation !== undefined) return outcome.location === expectedLocation;
    // Every refusal goes back to the posting page with a reason; acceptance does too, unless it
    // moves somewhere new. A bounce to a guard page is a refusal.
    if (/^\/(sign-in|vault\/(unlock|enroll|waiting)|verify-email|onboarding|account-deleted)\b/.test(outcome.location))
        return false;
    // A refusal flashes its reason for the next page view.
    // The next full page view carries the flash, as the browser would render it.
    const page = await client.get(outcome.location || '/', { maxRedirects: 0 });
    const text = (await page.text()).replaceAll('&quot;', '"').replaceAll('\\"', '"');
    return !/"actionError":"[^"]/.test(text) && !/"errors":\{"[^"]/.test(text);
}

export const keyForm = (key: string) => ({
    keyMode: 'import',
    encryptionKey: key,
    encryptionKeyConfirm: key,
    keyBackupAck: 'yes',
});

/** Sign up through the real form; Laravel signs the new account in. */
export async function signUp(label: string, email: string, accountType: 'org' | 'seeker') {
    await resetRateLimits();
    const client = await newClient();
    const after = Date.now();
    const outcome = await submit(client, 'post', '/sign-up', {
        name: `Matrix ${label}`,
        email,
        password: PASSWORD,
        ...(accountType === 'org' ? { account_type: 'org' } : {}),
    });
    expect(outcome.status, `sign up ${label}: ${outcome.body.slice(0, 200)}`).toBe(302);
    return { client, after };
}

/** Follow the emailed verification link with the account's own session. */
export async function verifyByEmail(client: APIRequestContext, email: string, after: number) {
    const mail = await waitForEmail(email, 'Verify your email: Recruvault', after);
    const response = await client.get(mail.ctaUrl!, { maxRedirects: 0 });
    expect(response.status(), 'verification link').toBe(302);
}

/** A separate browser session for an existing account (no vault unlock yet). */
export async function signIn(email: string, password = PASSWORD) {
    await resetRateLimits();
    const client = await newClient();
    const outcome = await submit(client, 'post', '/sign-in', { email, password });
    expect(outcome.location, `sign in ${email}`).not.toBe('/sign-in');
    return client;
}

export async function unlock(client: APIRequestContext, key: string) {
    const outcome = await submit(client, 'post', '/vault/unlock', { encryptionKey: key }, { json: true });
    expect(outcome.status, `unlock: ${outcome.body.slice(0, 160)}`).toBeLessThan(400);
}

/** Keys and markers must never appear in a refusal body. */
export function expectNoLeak(body: string, secrets: string[], context: string) {
    for (const secret of secrets) {
        if (secret && body.includes(secret)) {
            // Name which kind of value leaked, never the value itself.
            const at = body.indexOf(secret);
            const around = body.slice(Math.max(0, at - 60), at).replace(/[A-Za-z0-9_-]{16,}/g, '<redacted>');
            throw new Error(`${context}: response body contains protected data (after: ${JSON.stringify(around)}).`);
        }
    }
}
