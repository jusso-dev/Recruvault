import { createHmac, randomBytes, randomUUID } from 'node:crypto';
import { readFileSync } from 'node:fs';

import { GetObjectCommand, ListObjectsV2Command } from '@aws-sdk/client-s3';
import { expect, test, type APIRequestContext, type APIResponse } from '@playwright/test';
import { PDFDocument } from 'pdf-lib';

import * as rows from './db';
import { s3 } from './global-setup';
import { BOOTSTRAP_TOKEN, waitForEmail } from './helpers';
import {
    PASSWORD,
    SESSION_COOKIE,
    clientWithCookie,
    cookieHeaderOf,
    cookies,
    expectNoLeak,
    keyForm,
    newClient,
    newCustomerKey,
    signIn,
    signUp,
    submit,
    succeeded,
    unlock,
    verifyByEmail,
    type Form,
    type Method,
    type Outcome,
} from './matrix-helpers';

/**
 * Release-gating security matrix, ported from the TypeScript suite: every principal and
 * credential against every sensitive target, by direct HTTP request. Each TypeScript Server Action
 * is a Rust route here, posted with the CSRF token a browser holds; REST routes get raw bearer
 * keys; document, export and link routes get the cookies a real browser would. Refusals are
 * asserted on status, redirect and flashed reason, state is snapshotted around every refused
 * call, and each allowed path is exercised so a refusal cannot pass vacuously.
 */

test.describe.configure({ mode: 'serial', timeout: 900_000 });

const RUN = randomBytes(4).toString('hex');
const MARK = {
    evidence: `MATRIX-EVIDENCE-${RUN}`,
    field: `MATRIX-FIELD-${RUN}`,
    walletA: `MATRIX-WALLET-A-${RUN}`,
    walletB: `MATRIX-WALLET-B-${RUN}`,
    walletItem: `MATRIX-ITEM-${RUN}`,
    jd: `MATRIX-JD-${RUN}`,
};
const KEYS = { orgA: newCustomerKey(), orgB: newCustomerKey(), seekerA: newCustomerKey(), seekerB: newCustomerKey() };
const WEBHOOK_SECRET = 'whsec_' + Buffer.from('e2e-webhook-secret-not-for-production').toString('base64');

const email = (label: string) => `sm-${label}-${RUN}@e2e.recruvault.test`.toLowerCase();
const ORG_SCOPES = [
    'reports:read',
    'roles:read',
    'roles:write',
    'jd:write',
    'invitations:send',
    'submissions:read',
    'submissions:write',
    'match:read',
] as const;
const SEEKER_SCOPES = ['profile:read', 'profile:write', 'documents:read', 'applications:read'] as const;

type Label =
    | 'anonymous'
    | 'forgedCookie'
    | 'ownerAExpired'
    | 'ownerARevoked'
    | 'seekerAExpired'
    | 'seekerARevoked'
    | 'unverifiedOrg'
    | 'orglessOrg'
    | 'ownerA'
    | 'ownerALocked'
    | 'adminA'
    | 'recruiterA'
    | 'reviewerA'
    | 'complianceA'
    | 'ownerB'
    | 'seekerA'
    | 'seekerALocked'
    | 'seekerB'
    | 'seekerUnenrolled'
    | 'inviteeUnverified'
    | 'revokedInvitee'
    | 'passwordInvitee'
    | 'removedSenderInvitee'
    | 'tempAdminA'
    | 'platformOwner';

const P = new Map<Label, APIRequestContext>();
const who = (label: Label) => {
    const client = P.get(label);
    if (!client) throw new Error(`Principal ${label} was not created.`);
    return client;
};

const w = {
    orgA: '',
    orgB: '',
    reqA: '',
    reqB: '',
    reqRecruiter: '',
    templateA: '',
    subA: '',
    docA: '',
    jdA: '',
    tokenA: '',
    tokenForward: '',
    tokenRevoked: '',
    tokenExpired: '',
    tokenLockout: '',
    atForwardId: '',
    memReviewerA: '',
    reviewerAId: '',
    recruiterAId: '',
    ownerBId: '',
    invitePendingId: '',
    invitePendingToken: '',
    inviteSeekerToken: '',
    inviteRevokedToken: '',
    invitePasswordToken: '',
    inviteRemovedSenderToken: '',
    inviteTokens: new Map<string, string>(),
    walletDocA: '',
    walletDocB: '',
    walletItemA: '',
    orgKeys: new Map<string, string>(),
    orgKeyIds: new Map<string, string>(),
    seekerKeys: new Map<string, string>(),
    seekerKeyIds: new Map<string, string>(),
    orgBKey: '',
    recruiterKey: '',
    linkTokens: [] as string[],
};

function protectedValues() {
    return [
        ...Object.values(MARK),
        ...Object.values(KEYS),
        ...w.orgKeys.values(),
        ...w.seekerKeys.values(),
        w.orgBKey,
        w.recruiterKey,
        ...w.inviteTokens.values(),
        w.invitePendingToken,
        w.inviteSeekerToken,
    ].filter(Boolean);
}

let basePdf = Buffer.alloc(0);
const pdf = (marker: string, name = 'matrix.pdf') => ({
    name,
    mimeType: 'application/pdf',
    buffer: Buffer.concat([basePdf, Buffer.from(`\n% ${marker}\n`, 'latin1')]),
});

const tokenFromUrl = (url: string) => new URL(url).pathname.split('/')[2];

// ---------------------------------------------------------------------------
// Principals and fixtures
// ---------------------------------------------------------------------------

async function orgAccount(label: string) {
    const { client, after } = await signUp(label, email(label), 'org');
    await verifyByEmail(client, email(label), after);
    return client;
}

async function seekerAccount(label: Label, key?: string) {
    const { client, after } = await signUp(label, email(label), 'seeker');
    await verifyByEmail(client, email(label), after);
    await client.get('/overview', { maxRedirects: 0 });
    P.set(label, client);
    if (key) await ok(label, 'post', '/vault/enroll', keyForm(key), { json: true });
    return client;
}

async function ok(
    label: Label,
    method: Method,
    path: string,
    form: Form = {},
    options: { json?: boolean; to?: string } = {},
) {
    const outcome = await submit(who(label), method, path, form, options);
    expect(
        await succeeded(who(label), outcome, options.to),
        `${method.toUpperCase()} ${path} as ${label}: ${outcome.status} ${outcome.location} ${outcome.body.slice(0, 160)}`,
    ).toBe(true);
    return outcome;
}

async function inviteToken(recipient: string, role: string, sender: Label = 'ownerA') {
    await rows.resetRateLimits();
    const after = Date.now();
    await ok(sender, 'post', '/dashboard/settings/invitations', { email: recipient, role });
    const mail = await waitForEmail(recipient, /^Join .* on Recruvault$/, after);
    const token = tokenFromUrl(mail.ctaUrl!);
    const id = (await rows.one<{ id: string }>(
        `select id from org_invitations where email = $1 order by created_at desc limit 1`,
        [recipient],
    ))!.id;
    return { id, token };
}

async function joinByInvitation(label: Label, role: string) {
    const { token } = await inviteToken(email(label), role);
    const { client, after } = await signUp(label, email(label), 'seeker');
    await verifyByEmail(client, email(label), after);
    P.set(label, client);
    await ok(label, 'post', `/invite/${token}`, { password: PASSWORD }, { to: '/vault/unlock' });
    await unlock(client, KEYS.orgA);
    w.inviteTokens.set(label, token);
}

async function verifiedInvitee(label: Label, address: string) {
    const { client, after } = await signUp(label, address, 'seeker');
    await verifyByEmail(client, address, after);
    P.set(label, client);
}

async function secondSession(account: string) {
    return signIn(email(account));
}

async function invitation(label: Label, requestId: string, recipient: string) {
    const after = Date.now();
    await ok(label, 'post', `/dashboard/requests/${requestId}/links`, { recipient_email: recipient });
    const mail = await waitForEmail(recipient, /has requested information securely/, after);
    const token = tokenFromUrl(mail.ctaUrl!);
    w.linkTokens.push(token);
    return token;
}

async function otpFor(client: APIRequestContext, token: string, recipient: string) {
    await rows.resetRateLimits();
    const after = Date.now();
    await submit(client, 'post', `/r/${token}/code`);
    return (await waitForEmail(recipient, 'Your Recruvault verification code', after)).code!;
}

async function createKey(label: Label, path: string, name: string, scopes: readonly string[]) {
    const outcome = await submit(who(label), 'post', path, {
        name,
        'scopes[]': [...scopes],
        ttl_days: '30',
        password: PASSWORD,
    });
    expect(outcome.status, `${name}: ${outcome.body.slice(0, 160)}`).toBe(302);
    // The plaintext is flashed once, for the next page view.
    const html = (await (await who(label).get(outcome.location, { maxRedirects: 0 })).text())
        .replaceAll('&quot;', '"')
        .replaceAll('\\"', '"');
    const key = /"apiKey":"(rv_[^"]+)"/.exec(html)?.[1];
    expect(key, `${name} revealed`).toBeTruthy();
    const table = path.startsWith('/dashboard') ? 'api_keys' : 'candidate_api_keys';
    const id = (await rows.one<{ id: string }>(`select id from ${table} where name = $1`, [name]))!.id;
    return { key: key!, id };
}

// ---------------------------------------------------------------------------
// Request helpers
// ---------------------------------------------------------------------------

const bearer = (key: string) => ({ authorization: `Bearer ${key}` });

interface Route {
    name: string;
    kind: 'org' | 'seeker';
    scope: string;
    call: (client: APIRequestContext, headers: Record<string, string>) => Promise<APIResponse>;
    mutates?: boolean;
}

function routes(): Route[] {
    return [
        {
            name: 'GET /api/v1/requests',
            kind: 'org',
            scope: 'roles:read',
            call: (c, h) => c.get('/api/v1/requests', { headers: h }),
        },
        {
            name: 'GET /api/v1/requests/:id',
            kind: 'org',
            scope: 'roles:read',
            call: (c, h) => c.get(`/api/v1/requests/${w.reqA}`, { headers: h }),
        },
        {
            name: 'POST /api/v1/requests',
            kind: 'org',
            scope: 'roles:write',
            mutates: true,
            call: (c, h) =>
                c.post('/api/v1/requests', {
                    headers: h,
                    data: { title: `Matrix API role ${RUN}`, fieldKeys: ['resume'] },
                }),
        },
        {
            name: 'POST /api/v1/requests/:id/jd',
            kind: 'org',
            scope: 'jd:write',
            mutates: true,
            call: (c, h) =>
                c.post(`/api/v1/requests/${w.reqA}/jd`, { headers: h, multipart: { jd: pdf(MARK.jd, 'jd.pdf') } }),
        },
        {
            name: 'POST /api/v1/requests/:id/send',
            kind: 'org',
            scope: 'invitations:send',
            mutates: true,
            call: (c, h) =>
                c.post(`/api/v1/requests/${w.reqA}/send`, { headers: h, data: { email: email('api-invitee') } }),
        },
        {
            name: 'GET /api/v1/requests/:id/submissions',
            kind: 'org',
            scope: 'submissions:read',
            call: (c, h) => c.get(`/api/v1/requests/${w.reqA}/submissions`, { headers: h }),
        },
        {
            name: 'PATCH /api/v1/requests/:id',
            kind: 'org',
            scope: 'roles:write',
            mutates: true,
            call: (c, h) => c.patch(`/api/v1/requests/${w.reqA}`, { headers: h, data: { status: 'open' } }),
        },
        {
            name: 'POST /api/v1/requests/:id/nda',
            kind: 'org',
            scope: 'jd:write',
            mutates: true,
            call: (c, h) =>
                c.post(`/api/v1/requests/${w.reqA}/nda`, { headers: h, multipart: { nda: pdf(MARK.jd, 'nda.pdf') } }),
        },
        {
            name: 'PATCH /api/v1/submissions/:id',
            kind: 'org',
            scope: 'submissions:write',
            mutates: true,
            call: (c, h) => c.patch(`/api/v1/submissions/${w.subA}`, { headers: h, data: { status: 'under_review' } }),
        },
        {
            name: 'GET /api/v1/reports/recruiter',
            kind: 'org',
            scope: 'reports:read',
            call: (c, h) => c.get('/api/v1/reports/recruiter', { headers: h }),
        },
        {
            name: 'POST /api/v1/match',
            kind: 'org',
            scope: 'match:read',
            call: (c, h) => c.post('/api/v1/match', { headers: h, data: { skills: ['matrix'] } }),
        },
        {
            name: 'GET /api/v1/me/profile',
            kind: 'seeker',
            scope: 'profile:read',
            call: (c, h) => c.get('/api/v1/me/profile', { headers: h }),
        },
        {
            name: 'PATCH /api/v1/me/profile',
            kind: 'seeker',
            scope: 'profile:write',
            mutates: true,
            call: (c, h) =>
                c.patch('/api/v1/me/profile', {
                    headers: h,
                    data: { discoverable: false, clearanceLevel: '', skills: ['matrix'] },
                }),
        },
        {
            name: 'GET /api/v1/me/documents',
            kind: 'seeker',
            scope: 'documents:read',
            call: (c, h) => c.get('/api/v1/me/documents', { headers: h }),
        },
        {
            name: 'GET /api/v1/me/applications',
            kind: 'seeker',
            scope: 'applications:read',
            call: (c, h) => c.get('/api/v1/me/applications', { headers: h }),
        },
    ];
}

async function expectDeniedResponse(response: APIResponse, statuses: number[], context: string) {
    const body = await response.text();
    expect(statuses, `${context}: HTTP ${response.status()} ${body.slice(0, 120)}`).toContain(response.status());
    expectNoLeak(body, protectedValues(), context);
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

test.describe('security matrix', () => {
    test.afterAll(async () => {
        for (const client of P.values()) await client.dispose();
    });

    test('builds every principal and fixture through direct requests', async () => {
        const document = await PDFDocument.create();
        document.addPage([300, 300]);
        basePdf = Buffer.from(await document.save({ useObjectStreams: false }));

        // The install is claimed first, by an account that is then only the platform owner.
        // Claim the install first unless the UI suite already has.
        if ((await rows.count(`select 1 from platform_bootstrap where consumed_at is not null`)) === 0) {
            const boot = await signUp('platform', email('platform'), 'seeker');
            await verifyByEmail(boot.client, email('platform'), boot.after);
            const setup = await submit(
                boot.client,
                'post',
                '/setup',
                {
                    organisationName: 'E2E Platform Bootstrap',
                    bootstrapToken: BOOTSTRAP_TOKEN,
                    ...keyForm(newCustomerKey()),
                },
                { json: true },
            );
            expect(setup.location).toBe('/dashboard');
            P.set('platformOwner', boot.client);
        }

        P.set('anonymous', await newClient());
        P.set('forgedCookie', await clientWithCookie(`${SESSION_COOKIE}=forged.c2lnbmF0dXJl`));

        P.set('ownerA', await orgAccount('ownera'));
        await ok(
            'ownerA',
            'post',
            '/organisations',
            { name: `Matrix Org A ${RUN}`, ...keyForm(KEYS.orgA) },
            { json: true },
        );
        w.orgA = (await rows.orgIdForEmail(email('ownera')))!;
        for (const [label, role] of [
            ['adminA', 'admin'],
            ['recruiterA', 'recruiter'],
            ['reviewerA', 'reviewer'],
            ['complianceA', 'compliance'],
        ] as const) {
            await joinByInvitation(label, role);
        }

        const pending = await inviteToken(email('pending'), 'reviewer');
        w.invitePendingId = pending.id;
        w.invitePendingToken = pending.token;
        P.set('inviteeUnverified', (await signUp('inviteeUnverified', email('pending'), 'seeker')).client);
        const withdrawn = await inviteToken(email('revokedinvite'), 'reviewer');
        w.inviteRevokedToken = withdrawn.token;
        await ok('ownerA', 'delete', `/dashboard/settings/invitations/${withdrawn.id}`);
        await verifiedInvitee('revokedInvitee', email('revokedinvite'));
        w.invitePasswordToken = (await inviteToken(email('pwinvitee'), 'reviewer')).token;
        await verifiedInvitee('passwordInvitee', email('pwinvitee'));
        await joinByInvitation('tempAdminA', 'admin');
        w.inviteRemovedSenderToken = (await inviteToken(email('removedsenderinvitee'), 'reviewer', 'tempAdminA')).token;
        await verifiedInvitee('removedSenderInvitee', email('removedsenderinvitee'));
        await ok('ownerA', 'delete', `/dashboard/settings/members/${await rows.membershipId(email('tempAdminA'))}`);
        w.memReviewerA = await rows.membershipId(email('reviewera'));
        w.reviewerAId = await rows.userId(email('reviewera'));
        w.recruiterAId = await rows.userId(email('recruitera'));

        P.set('ownerB', await orgAccount('ownerb'));
        await ok(
            'ownerB',
            'post',
            '/organisations',
            { name: `Matrix Org B ${RUN}`, ...keyForm(KEYS.orgB) },
            { json: true },
        );
        w.orgB = (await rows.orgIdForEmail(email('ownerb')))!;
        w.ownerBId = await rows.userId(email('ownerb'));

        P.set('orglessOrg', await orgAccount('orgless'));
        P.set('unverifiedOrg', (await signUp('unverified', email('unverified'), 'org')).client);

        await seekerAccount('seekerA', KEYS.seekerA);
        w.inviteSeekerToken = (await inviteToken(email('seekerA'), 'recruiter')).token;
        await seekerAccount('seekerB', KEYS.seekerB);
        await seekerAccount('seekerUnenrolled');

        // Session states: a second sign-in holds no customer key until unlocked.
        P.set('ownerALocked', await secondSession('ownera'));
        P.set('seekerALocked', await secondSession('seekera'));
        for (const [label, account] of [
            ['ownerAExpired', 'ownera'],
            ['seekerAExpired', 'seekera'],
        ] as const) {
            const session = await secondSession(account);
            if (label === 'ownerAExpired') await unlock(session, KEYS.orgA);
            P.set(label, session);
            // The cookie is encrypted, so expire the newest session row for the account: an
            // expired server-side session is one the store no longer accepts.
            await rows.query(
                `update sessions set last_activity = now() - interval '1 day' where id = (
                   select id from sessions where user_id = (select id from "user" where email = $1) order by last_activity desc limit 1)`,
                [email(account)],
            );
        }
        for (const [label, account] of [
            ['ownerARevoked', 'ownera'],
            ['seekerARevoked', 'seekera'],
        ] as const) {
            const session = await secondSession(account);
            const cookieHeader = await cookieHeaderOf(session);
            const out = await submit(session, 'post', '/sign-out');
            expect(out.status).toBeLessThan(400);
            await session.dispose();
            P.set(label, await clientWithCookie(cookieHeader));
        }

        // Roles, one saved as a template.
        await ok('ownerA', 'post', '/dashboard/requests', {
            title: `Matrix role A ${RUN}`,
            'fields[]': ['resume', 'clearance_id'],
            save_as_template: 'on',
            listed: 'on',
        });
        w.reqA = await rows.requestIdForTitle(`Matrix role A ${RUN}`);
        w.templateA = (await rows.one<{ id: string }>(`select id from request_templates where org_id = $1`, [
            w.orgA,
        ]))!.id;
        await ok('ownerB', 'post', '/dashboard/requests', { title: `Matrix role B ${RUN}`, 'fields[]': 'resume' });
        w.reqB = await rows.requestIdForTitle(`Matrix role B ${RUN}`);
        await ok('recruiterA', 'post', '/dashboard/requests', {
            title: `Matrix recruiter role ${RUN}`,
            'fields[]': 'resume',
        });
        w.reqRecruiter = await rows.requestIdForTitle(`Matrix recruiter role ${RUN}`);

        w.tokenA = await invitation('ownerA', w.reqA, email('seekerA'));
        w.tokenForward = await invitation('ownerA', w.reqA, email('forward'));
        w.tokenRevoked = await invitation('ownerA', w.reqA, email('revoked'));
        w.tokenExpired = await invitation('ownerA', w.reqA, email('expired'));
        w.tokenLockout = await invitation('ownerA', w.reqA, email('lockout'));
        w.atForwardId = (await rows.accessToken(w.tokenForward)).id;

        // seekerA applies through the secure link with a document.
        const code = await otpFor(who('seekerA'), w.tokenA, email('seekerA'));
        await submit(who('seekerA'), 'post', `/r/${w.tokenA}/verify`, { code });
        const fields = await rows.query<{ id: string; type: string }>(
            `select id, type from request_fields where request_id = $1 order by sort_order`,
            [w.reqA],
        );
        const answers: Form = { consent: 'on' };
        for (const field of fields) {
            if (field.type === 'file_upload') answers[`files[${field.id}]`] = pdf(MARK.evidence, 'evidence.pdf');
            else answers[`answers[${field.id}]`] = MARK.field;
        }
        const submitted = await submit(who('seekerA'), 'post', `/r/${w.tokenA}/respond`, answers);
        expect(submitted.location, `submit: ${submitted.body.slice(0, 160)}`).toBe(`/r/${w.tokenA}/done`);
        w.subA = (await rows.submissionForToken((await rows.accessToken(w.tokenA)).id)).id;
        w.docA = (await rows.one<{ document_id: string }>(
            `select document_id from submission_documents where submission_id = $1`,
            [w.subA],
        ))!.document_id;
        await ok('ownerA', 'post', `/dashboard/submissions/${w.subA}/shares`, { user_id: w.reviewerAId });

        await ok('seekerA', 'post', '/wallet/documents', { kind: 'resume', file: pdf(MARK.walletA, 'a.pdf') });
        await ok('seekerB', 'post', '/wallet/documents', { kind: 'resume', file: pdf(MARK.walletB, 'b.pdf') });
        await ok('seekerA', 'post', '/wallet/items', { kind: 'clearance_id', value: MARK.walletItem });
        const walletDoc = async (address: string) =>
            (await rows.one<{ id: string }>(
                `select w.id from wallet_documents w join candidate_accounts c on c.id = w.candidate_account_id join "user" u on u.id = c.user_id where u.email = $1`,
                [address],
            ))!.id;
        w.walletDocA = await walletDoc(email('seekerA'));
        w.walletDocB = await walletDoc(email('seekerB'));
        w.walletItemA = (await rows.one<{ id: string }>(
            `select w.id from wallet_items w join candidate_accounts c on c.id = w.candidate_account_id join "user" u on u.id = c.user_id where u.email = $1`,
            [email('seekerA')],
        ))!.id;

        for (const scope of [...ORG_SCOPES, 'all']) {
            const created = await createKey(
                'ownerA',
                '/dashboard/api-keys',
                `matrix-${scope}-${RUN}`,
                scope === 'all' ? ORG_SCOPES : [scope],
            );
            w.orgKeys.set(scope, created.key);
            w.orgKeyIds.set(scope, created.id);
        }
        for (const scope of [...SEEKER_SCOPES, 'all']) {
            const created = await createKey(
                'seekerA',
                '/integrations/api-keys',
                `matrix-seeker-${scope}-${RUN}`,
                scope === 'all' ? SEEKER_SCOPES : [scope],
            );
            w.seekerKeys.set(scope, created.key);
            w.seekerKeyIds.set(scope, created.id);
        }
        w.recruiterKey = (
            await createKey('recruiterA', '/dashboard/api-keys', `matrix-recruiter-${RUN}`, ORG_SCOPES)
        ).key;
        w.orgBKey = (await createKey('ownerB', '/dashboard/api-keys', `matrix-b-${RUN}`, ORG_SCOPES)).key;
        for (const name of ['revoked', 'expired']) {
            const created = await createKey('ownerA', '/dashboard/api-keys', `matrix-${name}-${RUN}`, ['roles:read']);
            w.orgKeys.set(name, created.key);
            if (name === 'revoked') await ok('ownerA', 'delete', `/dashboard/api-keys/${created.id}`);
            else await rows.expireApiKey(`matrix-${name}-${RUN}`);
        }
    });

    test('every route that changes state refuses every principal without the right', async () => {
        await rows.resetRateLimits();
        const failures: string[] = [];
        for (const cell of routeCells()) {
            const before = cell.state ? await cell.state() : undefined;
            for (const label of cell.deny) {
                const outcome = await submit(who(label), cell.method, cell.path(), cell.input(label), {
                    json: cell.json,
                });
                if (await succeeded(who(label), outcome)) {
                    failures.push(
                        `${cell.method.toUpperCase()} ${cell.name} as ${label}: allowed (${outcome.status} ${outcome.location})`,
                    );
                }
                try {
                    // The error page echoes the caller's own request URL; only other data counts.
                    const echoed = cell.path().replaceAll('/', '\\/');
                    expectNoLeak(
                        outcome.body.replaceAll(echoed, '').replaceAll(cell.path(), ''),
                        protectedValues(),
                        `${cell.name} as ${label}`,
                    );
                } catch (error) {
                    failures.push((error as Error).message);
                }
            }
            if (cell.state) {
                const after = await cell.state();
                if (JSON.stringify(after) !== JSON.stringify(before)) {
                    failures.push(
                        `${cell.name}: a refused call changed state (${JSON.stringify(before)} -> ${JSON.stringify(after)})`,
                    );
                }
            }
        }
        expect(failures).toEqual([]);
    });

    test('every state-changing web route is in the matrix', async () => {
        const source = readFileSync('src/routes/web.rs', 'utf8');
        const declared = [...source.matchAll(/route\s*\.(post|put|patch|delete)\("([^"]+)"/g)].map(
            ([, method, path]) => `${method} ${path}`,
        );
        // Account, session and link-capability routes are covered by their own tests below or in
        // the UI suite; everything else must have a matrix cell.
        const covered = new Set([
            ...routeCells().map((cell) => `${cell.method} ${cell.template}`),
            'post /sign-in',
            'post /sign-up',
            'post /sign-out',
            'post /forgot-password',
            'post /reset-password',
            'post /magic-link',
            'post /passkeys/challenge',
            'post /passkeys/authenticate',
            'post /account/passkeys/options',
            'post /account/passkeys',
            'delete /account/passkeys/{id}',
            'post /verify-email',
            'post /vault/lock',
            'post /r/{token}/code',
            'post /r/{token}/verify',
            'post /r/{token}/respond',
            'post /r/{token}/draft',
            'post /invite/{token}',
        ]);
        expect(declared.filter((route) => !covered.has(route))).toEqual([]);
    });

    test("accepting an invitation needs the account password, and ends the account's other sessions", async () => {
        await rows.resetRateLimits();
        const token = w.invitePasswordToken;
        for (const [label, form] of [
            ['no password', {}],
            ['wrong password', { password: 'not-the-password' }],
        ] as const) {
            const outcome = await submit(who('passwordInvitee'), 'post', `/invite/${token}`, form);
            expect(await succeeded(who('passwordInvitee'), outcome), label).toBe(false);
        }
        expect(await rows.orgIdForEmail(email('pwinvitee'))).toBeNull();
        const removed = await submit(who('removedSenderInvitee'), 'post', `/invite/${w.inviteRemovedSenderToken}`, {
            password: PASSWORD,
        });
        expect(await succeeded(who('removedSenderInvitee'), removed)).toBe(false);
        expect(await rows.orgIdForEmail(email('removedsenderinvitee'))).toBeNull();

        const other = await secondSession('pwinvitee');
        const signedIn = async () =>
            !((await other.get('/verify-email', { maxRedirects: 0 })).headers()['location'] ?? '').includes('/sign-in');
        expect(await signedIn(), 'the other session starts signed in').toBe(true);
        await ok('passwordInvitee', 'post', `/invite/${token}`, { password: PASSWORD }, { to: '/vault/unlock' });
        expect(await rows.orgIdForEmail(email('pwinvitee'))).toBe(w.orgA);
        expect(await signedIn(), "accepting ends the account's other sessions").toBe(false);
        await other.dispose();
    });

    test('REST v1: each scoped key reaches only its own route', async () => {
        const failures: string[] = [];
        const client = who('anonymous');
        for (const route of routes()) {
            for (const [scope, key] of [...w.orgKeys, ...w.seekerKeys]) {
                if (scope === 'expired' || scope === 'revoked') continue;
                const isSeekerKey = [...w.seekerKeys.values()].includes(key);
                const allowed = isSeekerKey === (route.kind === 'seeker') && (scope === 'all' || scope === route.scope);
                const response = await route.call(client, bearer(key));
                const body = await response.text();
                if (allowed && response.status() >= 300)
                    failures.push(
                        `${route.name} with ${scope}: expected success, got ${response.status()} ${body.slice(0, 120)}`,
                    );
                if (!allowed && ![401, 403].includes(response.status()))
                    failures.push(
                        `${route.name} with ${isSeekerKey ? 'seeker ' : ''}${scope}: expected 401/403, got ${response.status()}`,
                    );
                if (!allowed) {
                    try {
                        expectNoLeak(body, [...protectedValues(), `Matrix role A ${RUN}`], route.name);
                    } catch (error) {
                        failures.push((error as Error).message);
                    }
                }
            }
        }
        expect(failures).toEqual([]);
        w.jdA = (await rows.one<{ jd_document_id: string }>(`select jd_document_id from requests where id = $1`, [
            w.reqA,
        ]))!.jd_document_id;
        expect(w.jdA).toBeTruthy();
    });

    test('REST v1: unusable keys and unauthorised sessions are refused on every route', async () => {
        const anon = who('anonymous');
        const badKeys: [string, Record<string, string>][] = [
            ['expired key', bearer(w.orgKeys.get('expired')!)],
            ['revoked key', bearer(w.orgKeys.get('revoked')!)],
            ['unknown rv_ key', bearer(`rv_${randomBytes(32).toString('base64url')}`)],
            ['key without the rv_ prefix', bearer(randomBytes(24).toString('hex'))],
            ['non-bearer scheme', { authorization: `Basic ${Buffer.from('user:pass').toString('base64')}` }],
            ['empty bearer', { authorization: 'Bearer ' }],
        ];
        for (const route of routes()) {
            for (const [label, headers] of badKeys) {
                await expectDeniedResponse(await route.call(anon, headers), [401], `${route.name} with ${label}`);
            }
            await expectDeniedResponse(
                await route.call(who('ownerA'), bearer(w.orgKeys.get('revoked')!)),
                [401],
                `${route.name} revoked key with a live session`,
            );
        }

        const sessions: [Label, number[] | 'ok'][] = [
            ['anonymous', [401]],
            ['forgedCookie', [401]],
            ['ownerAExpired', [401]],
            ['ownerARevoked', [401]],
            ['seekerAExpired', [401]],
            ['seekerARevoked', [401]],
            ['unverifiedOrg', [403]],
            ['orglessOrg', [403]],
            ['ownerALocked', [403]],
            ['seekerALocked', [403]],
            ['seekerUnenrolled', [403]],
            ['reviewerA', [403]],
            ['ownerA', 'ok'],
            ['seekerA', 'ok'],
        ];
        for (const route of routes().filter((candidate) => !candidate.mutates)) {
            for (const [label, expected] of sessions) {
                // Same-origin, as the dashboard's own JavaScript calls it.
                const xsrf = (await cookies(who(label))).find((c) => c.name === 'XSRF-TOKEN')?.value;
                const response = await route.call(who(label), xsrf ? { 'X-XSRF-TOKEN': decodeURIComponent(xsrf) } : {});
                const allowed =
                    expected === 'ok' &&
                    ((label === 'ownerA' && route.kind === 'org') || (label === 'seekerA' && route.kind === 'seeker'));
                if (allowed) expect(response.status(), `${route.name} as ${label}`).toBeLessThan(300);
                // A signed-in session's write without a CSRF token is refused before authorisation.
                else
                    await expectDeniedResponse(
                        response,
                        [...(expected === 'ok' ? [403] : expected), 419],
                        `${route.name} as ${label}`,
                    );
            }
        }

        for (const key of [w.orgKeys.get('all')!, w.seekerKeys.get('all')!]) {
            const described = await anon.get('/api/v1/me/key', { headers: bearer(key) });
            expect(described.ok()).toBe(true);
            expect(await described.text()).not.toContain(key.slice(11));
        }
        await expectDeniedResponse(
            await anon.get('/api/v1/me/key', { headers: bearer(w.orgKeys.get('revoked')!) }),
            [401],
            'describe revoked key',
        );
    });

    async function attemptsOnRoleA(headers: Record<string, string>) {
        const anon = who('anonymous');
        return [
            ['read role', 'read', await anon.get(`/api/v1/requests/${w.reqA}`, { headers })],
            [
                'change role status',
                'write',
                await anon.patch(`/api/v1/requests/${w.reqA}`, { headers, data: { status: 'archived' } }),
            ],
            ['list submissions', 'submissions', await anon.get(`/api/v1/requests/${w.reqA}/submissions`, { headers })],
            [
                'move an application',
                'submissions',
                await anon.patch(`/api/v1/submissions/${w.subA}`, { headers, data: { status: 'declined' } }),
            ],
            [
                'upload JD',
                'write',
                await anon.post(`/api/v1/requests/${w.reqA}/jd`, {
                    headers,
                    multipart: { jd: pdf('intruder', 'x.pdf') },
                }),
            ],
            [
                'upload NDA',
                'write',
                await anon.post(`/api/v1/requests/${w.reqA}/nda`, {
                    headers,
                    multipart: { nda: pdf('intruder', 'x.pdf') },
                }),
            ],
            [
                'send invitation',
                'write',
                await anon.post(`/api/v1/requests/${w.reqA}/send`, { headers, data: { email: email('cross-invite') } }),
            ],
        ] as const;
    }

    async function roleAState() {
        return {
            request: await rows.one(
                `select status, title, jd_document_id, nda_document_id from requests where id = $1`,
                [w.reqA],
            ),
            deliveries: await rows.count(`select 1 from deliveries where request_id = $1`, [w.reqA]),
            submission: await rows.one(`select status, purged_at from submissions where id = $1`, [w.subA]),
        };
    }

    test("REST v1: organisation B's key cannot read, change, upload to, or send from organisation A", async () => {
        const anon = who('anonymous');
        const b = bearer(w.orgBKey);
        const listed = await anon.get('/api/v1/requests', { headers: b });
        expect(listed.ok()).toBe(true);
        const ids = ((await listed.json()) as { requests: { id: string }[] }).requests.map((r) => r.id);
        expect(ids).toContain(w.reqB);
        expect(ids).not.toContain(w.reqA);
        const before = await roleAState();
        for (const [label, , response] of await attemptsOnRoleA(b))
            await expectDeniedResponse(response, [404], `org B ${label}`);
        expect(await roleAState()).toEqual(before);
        expect(await (await anon.get('/api/v1/reports/recruiter', { headers: b })).text()).not.toContain(w.reqA);
        const applications = await anon.get('/api/v1/me/applications', { headers: bearer(w.seekerKeys.get('all')!) });
        expect(((await applications.json()) as { applications: unknown[] }).applications).toHaveLength(1);
    });

    test("REST v1: a recruiter's key and session manage only roles that recruiter created", async () => {
        const anon = who('anonymous');
        const key = bearer(w.recruiterKey);
        expect((await anon.get(`/api/v1/requests/${w.reqRecruiter}`, { headers: key })).status()).toBe(200);
        expect(
            (
                await anon.patch(`/api/v1/requests/${w.reqRecruiter}`, { headers: key, data: { status: 'open' } })
            ).status(),
        ).toBe(200);
        expect((await anon.get(`/api/v1/requests/${w.reqRecruiter}/submissions`, { headers: key })).status()).toBe(200);
        const ids = (
            (await (await anon.get('/api/v1/requests', { headers: key })).json()) as { requests: { id: string }[] }
        ).requests.map((r) => r.id);
        expect(ids).toContain(w.reqRecruiter);
        expect(ids).not.toContain(w.reqA);

        const before = await roleAState();
        for (const [label, kind, response] of await attemptsOnRoleA(key)) {
            await expectDeniedResponse(response, kind === 'submissions' ? [403, 404] : [404], `recruiter ${label}`);
        }
        for (const path of [`/api/v1/requests/${w.reqA}`, `/api/v1/requests/${w.reqA}/submissions`]) {
            await expectDeniedResponse(await who('recruiterA').get(path), [403, 404], `recruiter session ${path}`);
        }
        expect(await roleAState()).toEqual(before);
    });

    test('submission documents and exports follow tenant, role, share, and vault state', async () => {
        const view = (label: Label, id: string, download = false) =>
            who(label).get(`/documents/${id}/view${download ? '?download=1' : ''}`);

        for (const label of ['ownerA', 'adminA', 'complianceA'] as const) {
            const response = await view(label, w.docA, true);
            expect(response.status(), `${label} download`).toBe(200);
            expect((await response.body()).includes(Buffer.from(MARK.evidence)), `${label} receives the document`).toBe(
                true,
            );
        }
        await expectDeniedResponse(await view('ownerALocked', w.docA), [409], 'locked owner');
        for (const label of [
            'anonymous',
            'forgedCookie',
            'ownerAExpired',
            'ownerARevoked',
            'ownerB',
            'seekerB',
            'orglessOrg',
            'unverifiedOrg',
        ] as const) {
            await expectDeniedResponse(await view(label, w.docA), [403], `document as ${label}`);
        }
        expect((await view('reviewerA', w.docA)).status(), 'reviewer while shared').toBe(200);
        await expectDeniedResponse(await view('reviewerA', w.docA, true), [403], 'reviewer download');
        await ok('ownerA', 'delete', `/dashboard/submissions/${w.subA}/shares/${w.reviewerAId}`);
        await expectDeniedResponse(await view('reviewerA', w.docA), [403], 'reviewer after unshare');
        await ok('ownerA', 'post', `/dashboard/submissions/${w.subA}/shares`, { user_id: w.reviewerAId });
        expect((await view('reviewerA', w.docA)).status(), 'reviewer after re-share').toBe(200);
        await expectDeniedResponse(await view('ownerA', randomUUID()), [404], 'unknown document');

        const exportA = (label: Label) =>
            who(label).get(`/dashboard/requests/${w.reqA}/export?format=json`, { maxRedirects: 0 });
        for (const label of ['ownerA', 'adminA', 'complianceA'] as const) {
            const response = await exportA(label);
            expect(response.status(), `${label} export`).toBe(200);
            expect(await response.text()).toContain(MARK.field);
        }
        for (const label of [
            'anonymous',
            'forgedCookie',
            'ownerAExpired',
            'reviewerA',
            'recruiterA',
            'seekerA',
            'unverifiedOrg',
            'ownerB',
        ] as const) {
            const response = await exportA(label);
            expect(response.status(), `export as ${label}`).not.toBe(200);
            expectNoLeak(await response.text(), protectedValues(), `export as ${label}`);
        }
        const locked = await exportA('ownerALocked');
        expect(locked.status()).toBeGreaterThanOrEqual(400);
        expectNoLeak(await locked.text(), protectedValues(), 'export while locked');
    });

    test("career documents stay with their owner and need the owner's key", async () => {
        const view = (label: Label, id: string) => who(label).get(`/wallet/documents/${id}/view`, { maxRedirects: 0 });
        const own = await view('seekerA', w.walletDocA);
        expect(own.status()).toBe(200);
        expect((await own.body()).includes(Buffer.from(MARK.walletA))).toBe(true);
        await expectDeniedResponse(await view('seekerALocked', w.walletDocA), [409], 'locked seeker');
        for (const label of ['seekerB', 'seekerUnenrolled'] as const) {
            await expectDeniedResponse(await view(label, w.walletDocA), [404], `wallet document as ${label}`);
        }
        for (const label of [
            'anonymous',
            'forgedCookie',
            'seekerAExpired',
            'seekerARevoked',
            'ownerA',
            'complianceA',
        ] as const) {
            const response = await view(label, w.walletDocA);
            expect(response.status(), `wallet document as ${label}`).not.toBe(200);
            expectNoLeak(await response.text(), protectedValues(), `wallet document as ${label}`);
        }
        await expectDeniedResponse(await view('seekerA', w.walletDocB), [404], 'seeker A reading seeker B');
        await expectDeniedResponse(await view('seekerA', w.docA), [404], 'evidence via wallet route');
    });

    test('secure links: forwarded, replayed, wrong, exhausted, revoked, expired, consumed, and forged', async () => {
        const anon = who('anonymous');
        const verify = (client: APIRequestContext, token: string, code: string) =>
            submit(client, 'post', `/r/${token}/verify`, { code });
        const respondPage = (client: APIRequestContext, token: string) =>
            client.get(`/r/${token}/respond`, { maxRedirects: 0 });

        // Forwarded: the code goes only to the invited address.
        const recipient = await newClient();
        const forwardCode = await otpFor(recipient, w.tokenForward, email('forward'));
        const stranger = who('seekerB');
        await verify(stranger, w.tokenForward, forwardCode === '000000' ? '111111' : '000000');
        expect((await respondPage(stranger, w.tokenForward)).status()).toBe(302);
        const strangerSubmit = await submit(stranger, 'post', `/r/${w.tokenForward}/respond`, { consent: 'on' });
        expect(strangerSubmit.location).not.toContain('/done');
        expect(
            await rows.count(`select 1 from submissions where access_token_id = $1 and status <> 'started'`, [
                w.atForwardId,
            ]),
        ).toBe(0);

        // The recipient verifies; replaying the same code from another browser fails.
        await verify(recipient, w.tokenForward, forwardCode);
        expect((await respondPage(recipient, w.tokenForward)).status()).toBe(200);
        await verify(stranger, w.tokenForward, forwardCode);
        expect((await respondPage(stranger, w.tokenForward)).status()).toBe(302);

        // A verified link session opens the role's JD, not another applicant's evidence.
        expect((await recipient.get(`/documents/${w.jdA}/view`)).status()).toBe(200);
        await expectDeniedResponse(
            await recipient.get(`/documents/${w.docA}/view`),
            [403],
            'link session reading evidence',
        );
        await expectDeniedResponse(await anon.get(`/documents/${w.jdA}/view`), [403], 'JD without a link session');

        // Exhausted attempts lock the code even when the right one arrives.
        const lockoutClient = await newClient();
        const lockoutCode = await otpFor(lockoutClient, w.tokenLockout, email('lockout'));
        const wrong = lockoutCode === '000000' ? '111111' : '000000';
        for (let attempt = 0; attempt < 5; attempt += 1) await verify(lockoutClient, w.tokenLockout, wrong);
        await verify(lockoutClient, w.tokenLockout, lockoutCode);
        expect((await respondPage(lockoutClient, w.tokenLockout)).status(), 'code after lockout').toBe(302);

        // Revoked through the recruiter's own route; expired by time; unknown.
        await ok('ownerA', 'delete', `/dashboard/links/${(await rows.accessToken(w.tokenRevoked)).id}`);
        const closedReason = async (token: string) =>
            /"reason":"([a-z]+)"/.exec((await (await anon.get(`/r/${token}`)).text()).replaceAll('&quot;', '"'))?.[1];
        expect(await closedReason(w.tokenRevoked)).toBe('revoked');
        await rows.expireAccessToken(w.tokenExpired);
        expect(await closedReason(w.tokenExpired)).toBe('expired');
        expect(await closedReason(randomBytes(32).toString('base64url'))).toBe('invalid');
        const expiredCode = await submit(anon, 'post', `/r/${w.tokenExpired}/code`);
        expect(expiredCode.status).toBeGreaterThanOrEqual(300);
        expect(
            await rows.one(`select otp_hash from access_tokens where token_hash = $1`, [rows.sha256(w.tokenExpired)]),
        ).toEqual({ otp_hash: null });

        // Consumed: the applicant's own link cannot be reopened or resubmitted.
        expect(await closedReason(w.tokenA)).toBe('completed');
        const resubmit = await submit(who('seekerA'), 'post', `/r/${w.tokenA}/respond`, { consent: 'on' });
        expect(resubmit.location).not.toContain('/done');
        expect(
            await rows.count(`select 1 from submissions where access_token_id = $1`, [
                (await rows.accessToken(w.tokenA)).id,
            ]),
        ).toBe(1);

        // A link-session cookie with a forged signature is ignored.
        const forged = await clientWithCookie(
            `rv_link_session=${w.atForwardId}.${Date.now() + 3_600_000}.${randomBytes(32).toString('base64url')}`,
        );
        await expectDeniedResponse(await forged.get(`/documents/${w.jdA}/view`), [403], 'forged link session');
        const forgedDraft = await submit(forged, 'post', `/r/${w.tokenForward}/draft`, {});
        expect(forgedDraft.location).not.toBe(`/r/${w.tokenForward}/respond`);
        for (const client of [recipient, lockoutClient, forged]) await client.dispose();
    });

    test('onboarding cannot create a workspace or vault data without a customer key', async () => {
        const orgsBefore = await rows.count(`select 1 from organisations`);
        for (const [label, form] of [
            ['no key', { name: `Matrix keyless ${RUN}` }],
            ['unacknowledged key', { name: `Matrix keyless ${RUN}`, ...keyForm(newCustomerKey()), keyBackupAck: '' }],
            [
                'mismatched key',
                { name: `Matrix keyless ${RUN}`, ...keyForm(newCustomerKey()), encryptionKeyConfirm: newCustomerKey() },
            ],
            ['weak key', { name: `Matrix keyless ${RUN}`, ...keyForm('A'.repeat(43)) }],
        ] as const) {
            const outcome = await submit(who('orglessOrg'), 'post', '/organisations', form, { json: true });
            expect(await succeeded(who('orglessOrg'), outcome), label).toBe(false);
        }
        expect(await rows.count(`select 1 from organisations`)).toBe(orgsBefore);
        expect(await rows.orgIdForEmail(email('orgless'))).toBeNull();

        const counts = () =>
            rows.one(
                `select (select count(*) from wallet_items w where w.candidate_account_id = c.id)::int as items,
                        (select count(*) from wallet_documents w where w.candidate_account_id = c.id)::int as documents,
                        (select count(*) from vault_keys v where v.owner_type = 'candidate' and v.owner_id = c.id)::int as vaults
                 from candidate_accounts c join "user" u on u.id = c.user_id where u.email = $1`,
                [email('seekerUnenrolled')],
            );
        const before = await counts();
        expect(before).toEqual({ items: 0, documents: 0, vaults: 0 });
        for (const [path, form] of [
            ['/wallet/items', { kind: 'clearance_id', value: 'x' }],
            ['/wallet/documents', { kind: 'resume', file: pdf('unenrolled') }],
            [
                '/integrations/api-keys',
                { name: 'unenrolled', 'scopes[]': 'profile:read', ttl_days: '30', password: PASSWORD },
            ],
        ] as const) {
            const outcome = await submit(who('seekerUnenrolled'), 'post', path, form as Form);
            expect(await succeeded(who('seekerUnenrolled'), outcome), path).toBe(false);
        }
        expect(await counts()).toEqual(before);

        const setup = await submit(
            who('orglessOrg'),
            'post',
            '/setup',
            { organisationName: 'Matrix takeover', bootstrapToken: BOOTSTRAP_TOKEN, ...keyForm(newCustomerKey()) },
            { json: true },
        );
        expect(await succeeded(who('orglessOrg'), setup)).toBe(false);
        expect(await rows.count(`select 1 from organisations`)).toBe(orgsBefore);
    });

    test('Resend webhook: only fresh svix signatures change suppressions', async () => {
        const anon = who('anonymous');
        const target = email('bounce');
        const payload = JSON.stringify({ type: 'email.bounced', data: { to: [target] } });
        const signed = (id: string, ts: number, secret = WEBHOOK_SECRET) => {
            const key = Buffer.from(secret.replace(/^whsec_/, ''), 'base64');
            const signature = createHmac('sha256', key).update(`${id}.${ts}.${payload}`).digest('base64');
            return {
                'svix-id': id,
                'svix-timestamp': String(ts),
                'svix-signature': `v1,${signature}`,
                'content-type': 'application/json',
            };
        };
        const now = Math.floor(Date.now() / 1000);
        const post = (headers: Record<string, string>) => anon.post('/api/webhooks/resend', { headers, data: payload });
        const suppressed = async () => (await rows.count(`select 1 from suppressions where email = $1`, [target])) > 0;
        for (const [label, headers] of [
            ['unsigned', { 'content-type': 'application/json' }],
            ['wrong secret', signed('msg_1', now, 'whsec_' + randomBytes(24).toString('base64'))],
            ['stale timestamp', signed('msg_2', now - 600)],
            ['future timestamp', signed('msg_3', now + 600)],
            ['malformed signature', { ...signed('msg_4', now), 'svix-signature': 'v1,AAAA' }],
        ] as const) {
            expect((await post(headers)).status(), label).toBe(401);
        }
        expect(await suppressed()).toBe(false);
        expect((await post(signed('msg_ok', now))).status()).toBe(200);
        expect(await suppressed()).toBe(true);
        expect((await post(signed('msg_ok', now))).status()).toBe(200);
    });

    test('only the applicant can withdraw their application', async () => {
        await ok('seekerA', 'post', `/applications/${w.subA}/withdraw`);
        expect(
            (await rows.one<{ status: string }>(`select status from submissions where id = $1`, [w.subA]))!.status,
        ).toBe('withdrawn');
    });

    test('no plaintext, customer key, API key, or link token reaches object storage or the database', async () => {
        const secrets = [
            ...Object.values(MARK),
            ...Object.values(KEYS),
            ...w.orgKeys.values(),
            ...w.seekerKeys.values(),
            w.orgBKey,
            w.recruiterKey,
            ...w.linkTokens,
            ...w.inviteTokens.values(),
            w.invitePendingToken,
            w.inviteSeekerToken,
            w.inviteRevokedToken,
        ];
        const client = s3();
        let objects = 0;
        let token: string | undefined;
        do {
            const page = await client.send(
                new ListObjectsV2Command({ Bucket: process.env.E2E_S3_BUCKET, ContinuationToken: token }),
            );
            for (const object of page.Contents ?? []) {
                const got = await client.send(
                    new GetObjectCommand({ Bucket: process.env.E2E_S3_BUCKET, Key: object.Key }),
                );
                const bytes = Buffer.from(await got.Body!.transformToByteArray());
                objects += 1;
                for (const secret of secrets)
                    expect(bytes.includes(Buffer.from(secret)), `object ${objects} contains protected data`).toBe(
                        false,
                    );
            }
            token = page.NextContinuationToken;
        } while (token);
        expect(objects).toBeGreaterThanOrEqual(4);

        const tables = await rows.query<{ tablename: string }>(
            `select tablename from pg_tables where schemaname = 'public'`,
        );
        const leaks: string[] = [];
        for (const { tablename } of tables) {
            const text = (await rows.query<{ row: string }>(`select row_to_json(t)::text as row from "${tablename}" t`))
                .map((r) => r.row)
                .join('\n');
            secrets.forEach((secret, index) => {
                // Name the table and the kind of value, never the value.
                if (secret && text.includes(secret)) leaks.push(`${tablename}: protected value #${index}`);
            });
        }
        expect(leaks, 'database rows contain protected data').toEqual([]);
    });

    test('recruiters cannot reach submissions on roles they do not own', async () => {
        const document = await who('recruiterA').get(`/documents/${w.docA}/view`);
        expect.soft(document.status(), "recruiter reading another recruiter's evidence").toBe(403);
        const before = await rows.count(`select 1 from submission_shares where submission_id = $1`, [w.subA]);
        const selfShare = await submit(who('recruiterA'), 'post', `/dashboard/submissions/${w.subA}/shares`, {
            user_id: w.recruiterAId,
        });
        expect.soft(await succeeded(who('recruiterA'), selfShare), 'recruiter self-share').toBe(false);
        expect(await rows.count(`select 1 from submission_shares where submission_id = $1`, [w.subA])).toBe(before);
    });
});

// ---------------------------------------------------------------------------
// Route matrix: the TypeScript Server Action matrix, one cell per Rust route
// ---------------------------------------------------------------------------

interface RouteCell {
    name: string;
    method: Method;
    /** The route as declared in src/routes/web.rs. */
    template: string;
    path: () => string;
    deny: Label[];
    input: (label: Label) => Form;
    json?: boolean;
    state?: () => Promise<unknown>;
}

const ORG_OUTSIDERS: Label[] = [
    'anonymous',
    'forgedCookie',
    'ownerAExpired',
    'ownerARevoked',
    'unverifiedOrg',
    'orglessOrg',
    'seekerA',
];
const SEEKER_OUTSIDERS: Label[] = [
    'anonymous',
    'forgedCookie',
    'seekerAExpired',
    'seekerARevoked',
    'ownerA',
    'unverifiedOrg',
];
const form = (values: Form) => () => values;
const none = () => ({});

function backupForm(): Form {
    return {
        enabled: 'on',
        hour_utc: '3',
        retain_count: '7',
        r2_account_id: '0123456789abcdef0123456789abcdef',
        r2_bucket: 'matrix-bucket',
        r2_access_key_id: 'matrixaccesskeyid',
        r2_secret_access_key: 'matrix-secret-value-long',
    };
}

function cell(
    method: Method,
    template: string,
    params: () => Record<string, string>,
    rest: Omit<RouteCell, 'name' | 'method' | 'template' | 'path'>,
): RouteCell {
    return {
        name: template,
        method,
        template,
        path: () => template.replace(/\{([^}]+)\}/g, (_, name: string) => params()[name] ?? 'x'),
        ...rest,
    };
}

function routeCells(): RouteCell[] {
    const q =
        <T>(text: string, values: unknown[] = []) =>
        () =>
            rows.query(text, values) as Promise<T>;
    const keyStillWorks = async () => {
        const client = await newClient();
        const status = (await client.get('/api/v1/requests', { headers: bearer(w.orgKeys.get('all')!) })).status();
        await client.dispose();
        return status;
    };
    const keyRevoked = (table: string, id: string) =>
        q(`select revoked_at is not null as revoked from ${table} where id = $1`, [id]);
    const p = (values: Record<string, string>) => () => values;

    return [
        // --- organisation and membership ---
        cell('post', '/organisations', p({}), {
            deny: ['anonymous', 'forgedCookie', 'seekerA', 'unverifiedOrg', 'ownerA', 'ownerAExpired'],
            input: form({ name: `Matrix intruder ${RUN}`, ...keyForm(newCustomerKey()) }),
            json: true,
            state: () => rows.count(`select 1 from organisations`),
        }),
        cell('post', '/dashboard/settings/invitations', p({}), {
            deny: [...ORG_OUTSIDERS, 'ownerALocked', 'recruiterA', 'reviewerA', 'complianceA'],
            input: form({ email: email('intruder-invitee'), role: 'admin' }),
            state: () => rows.count(`select 1 from org_invitations where email = $1`, [email('intruder-invitee')]),
        }),
        cell('delete', '/dashboard/settings/invitations/{id}', () => ({ id: w.invitePendingId }), {
            deny: [...ORG_OUTSIDERS, 'recruiterA', 'reviewerA', 'complianceA', 'ownerB'],
            input: none,
            state: q(`select revoked_at from org_invitations where id = $1`, [w.invitePendingId]),
        }),
        cell('post', '/invite/{token}', () => ({ token: w.invitePendingToken }), {
            // Each principal presents the pending link with their real password: the wrong
            // address, an unverified match, a career record, or an existing membership.
            deny: [
                'anonymous',
                'forgedCookie',
                'inviteeUnverified',
                'seekerA',
                'seekerB',
                'ownerB',
                'orglessOrg',
                'adminA',
            ],
            input: form({ password: PASSWORD }),
            state: async () => [
                await rows.count(`select 1 from memberships where org_id = $1`, [w.orgA]),
                await rows.count(`select 1 from memberships where org_id = $1`, [w.orgB]),
                await rows.query(`select email, account_type from "user" where email = any($1) order by email`, [
                    [email('seekerA'), email('seekerB'), email('pending'), email('orgless')],
                ]),
            ],
        }),
        cell('patch', '/dashboard/settings/members/{id}', () => ({ id: w.memReviewerA }), {
            deny: [...ORG_OUTSIDERS, 'ownerALocked', 'recruiterA', 'reviewerA', 'complianceA', 'ownerB'],
            input: form({ role: 'admin' }),
            state: q(`select role from memberships where id = $1`, [w.memReviewerA]),
        }),
        cell('delete', '/dashboard/settings/members/{id}', () => ({ id: w.memReviewerA }), {
            deny: [...ORG_OUTSIDERS, 'recruiterA', 'reviewerA', 'complianceA', 'ownerB'],
            input: none,
            state: q(`select role from memberships where id = $1`, [w.memReviewerA]),
        }),
        cell('patch', '/dashboard/settings', p({}), {
            deny: [...ORG_OUTSIDERS, 'ownerALocked', 'recruiterA', 'reviewerA', 'complianceA'],
            input: form({ retention_days: '7', sender_name: 'Matrix intruder' }),
            state: q(`select retention_days, branding from organisations where id = $1`, [w.orgA]),
        }),
        cell('post', '/dashboard/settings/domain/verify', p({}), {
            deny: [...ORG_OUTSIDERS, 'ownerALocked', 'recruiterA', 'reviewerA', 'complianceA'],
            input: none,
            state: q(`select sending_domain_verified_at from organisations where id = $1`, [w.orgA]),
        }),
        // --- roles and links ---
        cell('post', '/dashboard/requests', p({}), {
            deny: [...ORG_OUTSIDERS, 'ownerALocked', 'reviewerA', 'complianceA'],
            input: form({ title: `Matrix intruder role ${RUN}`, 'fields[]': 'resume' }),
            state: () => rows.count(`select 1 from requests where org_id = $1`, [w.orgA]),
        }),
        cell('delete', '/dashboard/templates/{id}', () => ({ id: w.templateA }), {
            deny: [...ORG_OUTSIDERS, 'reviewerA', 'complianceA', 'ownerB'],
            input: none,
            state: q(`select id from request_templates where org_id = $1`, [w.orgA]),
        }),
        cell('post', '/dashboard/requests/{id}/links', () => ({ id: w.reqA }), {
            deny: [...ORG_OUTSIDERS, 'ownerALocked', 'recruiterA', 'reviewerA', 'complianceA', 'ownerB'],
            input: form({ recipient_email: email('intruder-invite') }),
            state: () => rows.count(`select 1 from deliveries where request_id = $1`, [w.reqA]),
        }),
        cell('delete', '/dashboard/links/{id}', () => ({ id: w.atForwardId }), {
            deny: [...ORG_OUTSIDERS, 'recruiterA', 'reviewerA', 'complianceA', 'ownerB'],
            input: none,
            state: q(`select revoked_at from access_tokens where id = $1`, [w.atForwardId]),
        }),
        cell('patch', '/dashboard/requests/{id}', () => ({ id: w.reqA }), {
            deny: [...ORG_OUTSIDERS, 'ownerALocked', 'recruiterA', 'reviewerA', 'complianceA', 'ownerB'],
            input: form({ status: 'archived' }),
            state: q(`select status from requests where id = $1`, [w.reqA]),
        }),
        cell('post', '/dashboard/submissions/{id}/shares', () => ({ id: w.subA }), {
            deny: [...ORG_OUTSIDERS, 'ownerALocked', 'recruiterA', 'reviewerA', 'complianceA', 'ownerB'],
            input: (label) => ({ user_id: label === 'ownerB' ? w.ownerBId : w.reviewerAId }),
            state: () => rows.count(`select 1 from submission_shares where submission_id = $1`, [w.subA]),
        }),
        cell('patch', '/dashboard/submissions/{id}', () => ({ id: w.subA }), {
            deny: [...ORG_OUTSIDERS, 'ownerALocked', 'reviewerA', 'recruiterA', 'ownerB'],
            input: form({ status: 'shortlisted' }),
            state: q(`select status from submissions where id = $1`, [w.subA]),
        }),
        cell('delete', '/dashboard/submissions/{id}/shares/{user}', () => ({ id: w.subA, user: w.reviewerAId }), {
            deny: [...ORG_OUTSIDERS, 'recruiterA', 'reviewerA', 'complianceA', 'ownerB'],
            input: none,
            state: () => rows.count(`select 1 from submission_shares where submission_id = $1`, [w.subA]),
        }),
        cell('delete', '/dashboard/submissions/{id}', () => ({ id: w.subA }), {
            deny: [...ORG_OUTSIDERS, 'recruiterA', 'reviewerA', 'ownerB'],
            input: none,
            state: q(`select purged_at from submissions where id = $1`, [w.subA]),
        }),
        cell('put', '/dashboard/job-alerts', p({}), {
            deny: [...ORG_OUTSIDERS, 'ownerALocked', 'reviewerA', 'complianceA'],
            input: form({ enabled: 'on', minimum_match_score: '60' }),
            state: q(`select enabled, minimum_match_score from recruiter_match_settings where org_id = $1`, [w.orgA]),
        }),
        // --- platform backups: only the platform organisation's owner ---
        cell('put', '/dashboard/settings/backups', p({}), {
            deny: [
                ...ORG_OUTSIDERS,
                'ownerALocked',
                'adminA',
                'recruiterA',
                'reviewerA',
                'complianceA',
                'ownerA',
                'ownerB',
            ],
            input: form(backupForm()),
            state: q(`select id from backup_config`),
        }),
        cell('post', '/dashboard/settings/backups/runs', p({}), {
            deny: [
                ...ORG_OUTSIDERS,
                'ownerALocked',
                'adminA',
                'recruiterA',
                'reviewerA',
                'complianceA',
                'ownerA',
                'ownerB',
            ],
            input: none,
            state: q(`select id from backup_runs`),
        }),
        // --- API keys ---
        cell('post', '/dashboard/api-keys', p({}), {
            deny: [...ORG_OUTSIDERS, 'ownerALocked', 'reviewerA', 'complianceA'],
            input: form({
                name: `matrix-intruder-${RUN}`,
                'scopes[]': 'roles:read',
                ttl_days: '30',
                password: PASSWORD,
            }),
            state: q(`select id from api_keys where name = $1`, [`matrix-intruder-${RUN}`]),
        }),
        cell('post', '/dashboard/api-keys/{id}/rotate', () => ({ id: w.orgKeyIds.get('all')! }), {
            deny: [...ORG_OUTSIDERS, 'adminA', 'recruiterA', 'reviewerA', 'complianceA', 'ownerB'],
            input: form({ ttl_days: '30', password: PASSWORD }),
            state: async () => [await keyRevoked('api_keys', w.orgKeyIds.get('all')!)(), await keyStillWorks()],
        }),
        cell('delete', '/dashboard/api-keys/{id}', () => ({ id: w.orgKeyIds.get('all')! }), {
            deny: [...ORG_OUTSIDERS, 'recruiterA', 'reviewerA', 'complianceA', 'ownerB'],
            input: none,
            state: async () => [await keyRevoked('api_keys', w.orgKeyIds.get('all')!)(), await keyStillWorks()],
        }),
        cell('post', '/integrations/api-keys', p({}), {
            deny: [...SEEKER_OUTSIDERS, 'seekerALocked', 'seekerUnenrolled'],
            input: form({
                name: `matrix-seeker-intruder-${RUN}`,
                'scopes[]': 'profile:read',
                ttl_days: '30',
                password: PASSWORD,
            }),
            state: q(`select id from candidate_api_keys where name = $1`, [`matrix-seeker-intruder-${RUN}`]),
        }),
        cell('post', '/integrations/api-keys/{id}/rotate', () => ({ id: w.seekerKeyIds.get('all')! }), {
            deny: [...SEEKER_OUTSIDERS, 'seekerB'],
            input: form({ ttl_days: '30', password: PASSWORD }),
            state: () => keyRevoked('candidate_api_keys', w.seekerKeyIds.get('all')!)(),
        }),
        cell('delete', '/integrations/api-keys/{id}', () => ({ id: w.seekerKeyIds.get('all')! }), {
            deny: [...SEEKER_OUTSIDERS, 'seekerB'],
            input: none,
            state: () => keyRevoked('candidate_api_keys', w.seekerKeyIds.get('all')!)(),
        }),
        // --- job seeker wallet and profile ---
        cell('post', '/wallet/items', p({}), {
            deny: [...SEEKER_OUTSIDERS, 'seekerALocked', 'seekerUnenrolled'],
            input: form({ kind: 'clearance_id', value: 'matrix-intruder' }),
            state: () => rows.count(`select 1 from wallet_items`),
        }),
        cell('delete', '/wallet/items/{id}', () => ({ id: w.walletItemA }), {
            deny: [...SEEKER_OUTSIDERS, 'seekerB', 'seekerUnenrolled'],
            input: none,
            state: () => rows.count(`select 1 from wallet_items where id = $1`, [w.walletItemA]),
        }),
        cell('post', '/wallet/documents', p({}), {
            deny: [...SEEKER_OUTSIDERS, 'seekerALocked', 'seekerUnenrolled'],
            input: () => ({ kind: 'resume', file: pdf('matrix-intruder') }),
            state: () => rows.count(`select 1 from wallet_documents`),
        }),
        cell('delete', '/wallet/documents/{id}', () => ({ id: w.walletDocA }), {
            deny: [...SEEKER_OUTSIDERS, 'seekerB', 'seekerUnenrolled'],
            input: none,
            state: () => rows.count(`select 1 from wallet_documents where id = $1`, [w.walletDocA]),
        }),
        cell('delete', '/wallet/shares/{id}', () => ({ id: randomUUID() }), {
            deny: [...SEEKER_OUTSIDERS, 'seekerB', 'seekerUnenrolled'],
            input: none,
            state: () => rows.count(`select 1 from wallet_shares where revoked_at is not null`),
        }),
        cell('post', '/roles/{id}/save', () => ({ id: w.reqA }), {
            deny: [...SEEKER_OUTSIDERS, 'seekerALocked', 'seekerUnenrolled'],
            input: none,
            state: () => rows.count(`select 1 from saved_roles`),
        }),
        cell('post', '/applications/{id}/withdraw', () => ({ id: w.subA }), {
            deny: [...SEEKER_OUTSIDERS, 'seekerB', 'seekerUnenrolled'],
            input: none,
            state: q(`select status from submissions where id = $1`, [w.subA]),
        }),
        cell('post', '/account/erase', p({}), {
            deny: SEEKER_OUTSIDERS,
            input: form({ confirm: 'DELETE' }),
            state: q(`select erased_at from "user" where email = $1`, [email('seekerA')]),
        }),
        cell('patch', '/wallet/discovery', p({}), {
            deny: [...SEEKER_OUTSIDERS, 'seekerALocked', 'seekerUnenrolled'],
            input: form({ discoverable: 'on', clearance_level: 'nv1', skills: 'intruder' }),
            state: () => rows.count(`select 1 from discovery_profiles`),
        }),
        cell('put', '/job-alerts', p({}), {
            deny: [...SEEKER_OUTSIDERS, 'seekerALocked', 'seekerUnenrolled'],
            input: form({ enabled: 'on', skills: 'intruder' }),
            state: () => rows.count(`select 1 from job_alert_subscriptions`),
        }),
        // --- customer key lifecycle ---
        cell('post', '/vault/enroll', p({}), {
            deny: ['anonymous', 'forgedCookie', 'seekerA', 'ownerA', 'adminA', 'ownerAExpired'],
            input: () => keyForm(newCustomerKey()),
            json: true,
            state: () => rows.count(`select 1 from vault_keys`),
        }),
        cell('post', '/vault/unlock', p({}), {
            deny: ['anonymous', 'forgedCookie', 'ownerALocked', 'seekerALocked', 'seekerUnenrolled', 'orglessOrg'],
            // Each locked principal presents a real key belonging to someone else.
            input: (label) => ({ encryptionKey: label === 'ownerALocked' ? KEYS.orgB : KEYS.seekerB }),
            json: true,
        }),
        cell('post', '/vault/rotate', p({}), {
            deny: ['anonymous', 'forgedCookie', 'adminA', 'reviewerA', 'ownerAExpired', 'orglessOrg'],
            input: () => ({ currentEncryptionKey: KEYS.orgA, ...keyForm(newCustomerKey()) }),
            json: true,
            state: () => rows.count(`select 1 from vault_rotations`),
        }),
        cell('post', '/vault/rotate/cancel', p({}), {
            deny: ['anonymous', 'forgedCookie', 'adminA', 'reviewerA', 'ownerAExpired', 'orglessOrg'],
            input: form({ currentEncryptionKey: KEYS.orgA }),
            json: true,
            state: () => rows.count(`select 1 from vault_rotations`),
        }),
        cell('post', '/vault/legacy-migration', p({}), {
            deny: ['anonymous', 'forgedCookie', 'adminA', 'ownerALocked', 'orglessOrg', 'seekerUnenrolled'],
            input: none,
        }),
        cell('post', '/setup', p({}), {
            deny: ['anonymous', 'ownerA', 'orglessOrg', 'seekerA'],
            input: () => ({
                organisationName: 'Matrix takeover',
                bootstrapToken: BOOTSTRAP_TOKEN,
                ...keyForm(newCustomerKey()),
            }),
            json: true,
            state: () => rows.count(`select 1 from organisations`),
        }),
    ];
}

export type { Outcome };
