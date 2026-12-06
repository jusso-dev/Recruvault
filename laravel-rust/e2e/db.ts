import { createHash } from 'node:crypto';

import { Client, type QueryResultRow } from 'pg';

/**
 * Database reads for the browser suites: ids the UI shows, forced expiry on synthetic sessions,
 * keys and links, and before/after snapshots proving a refused call changed nothing. Global
 * setup has already refused anything but a local `*_e2e` database.
 */
export async function query<T extends QueryResultRow>(text: string, values: unknown[] = []) {
    const client = new Client({ connectionString: process.env.E2E_DATABASE_URL });
    await client.connect();
    try {
        return (await client.query<T>(text, values)).rows;
    } finally {
        await client.end();
    }
}

export const sha256 = (value: string) => createHash('sha256').update(value).digest('hex');

/** Every principal shares 127.0.0.1, so per-IP budgets are cleared between steps. */
export async function resetRateLimits() {
    await query('delete from cache');
    await query('delete from link_rate_limits');
    await query('delete from rate_limit');
}

export async function one<T extends QueryResultRow>(text: string, values: unknown[] = []) {
    const [row] = await query<T>(text, values);
    return row;
}

export async function count(text: string, values: unknown[] = []) {
    const row = await one<{ n: string }>(`select count(*)::text as n from (${text}) t`, values);
    return Number(row.n);
}

export async function userId(email: string) {
    const row = await one<{ id: string }>(`select id from "user" where email = $1`, [email]);
    if (!row) throw new Error('No such user.');
    return row.id;
}

export async function membershipId(email: string) {
    const row = await one<{ id: string }>(
        `select m.id from memberships m join "user" u on u.id = m.user_id where u.email = $1`,
        [email],
    );
    if (!row) throw new Error('No membership.');
    return row.id;
}

export async function orgIdForEmail(email: string) {
    const row = await one<{ org_id: string }>(
        `select m.org_id from memberships m join "user" u on u.id = m.user_id where u.email = $1`,
        [email],
    );
    return row?.org_id ?? null;
}

export async function requestIdForTitle(title: string) {
    const row = await one<{ id: string }>(`select id from requests where title = $1 order by created_at desc limit 1`, [
        title,
    ]);
    if (!row) throw new Error(`No role titled ${title}`);
    return row.id;
}

export async function setUserEmailVerified(email: string, verified: boolean) {
    await query(`update "user" set email_verified = $2 where email = $1`, [email, verified]);
}

export async function accessToken(rawToken: string) {
    const row = await one<{ id: string; revoked_at: Date | null; consumed_at: Date | null }>(
        `select id, revoked_at, consumed_at from access_tokens where token_hash = $1`,
        [sha256(rawToken)],
    );
    if (!row) throw new Error('No such link.');
    return row;
}

// Timestamps are UTC in columns without a zone; write "expired" in UTC explicitly.
export async function expireAccessToken(rawToken: string) {
    await query(
        `update access_tokens set expires_at = (now() at time zone 'utc') - interval '1 hour' where token_hash = $1`,
        [sha256(rawToken)],
    );
}

export async function expireApiKey(name: string, table: 'api_keys' | 'candidate_api_keys' = 'api_keys') {
    await query(`update ${table} set expires_at = (now() at time zone 'utc') - interval '1 hour' where name = $1`, [
        name,
    ]);
}

/** Laravel sessions live in `sessions`; dropping the row ends that browser's session. */
export async function endSessionsFor(email: string, keep?: string) {
    await query(
        `delete from sessions where user_id = (select id from "user" where email = $1) and id <> coalesce($2, '')`,
        [email, keep ?? null],
    );
}

export async function submissionForToken(accessTokenId: string) {
    for (let attempt = 0; attempt < 40; attempt += 1) {
        const row = await one<{ id: string; status: string }>(
            `select id, status from submissions where access_token_id = $1 order by created_at desc limit 1`,
            [accessTokenId],
        );
        if (row) return row;
        await new Promise((resolve) => setTimeout(resolve, 250));
    }
    throw new Error('Submission was not created in time.');
}

export async function submissionIdForRequest(requestId: string) {
    const row = await one<{ id: string }>(
        `select id from submissions where request_id = $1 and status <> 'started' order by created_at desc limit 1`,
        [requestId],
    );
    if (!row) throw new Error('No submission.');
    return row.id;
}

/** Every value in every public table, as text, for at-rest leak checks. */
export async function allRowText() {
    const tables = await query<{ tablename: string }>(`select tablename from pg_tables where schemaname = 'public'`);
    const chunks: string[] = [];
    for (const { tablename } of tables) {
        const rows = await query<{ row: string }>(`select row_to_json(t)::text as row from "${tablename}" t`);
        for (const row of rows) chunks.push(row.row);
    }
    return chunks.join('\n');
}
