import { execFileSync } from 'node:child_process';
import { chmodSync, mkdirSync, rmSync } from 'node:fs';

import {
    CreateBucketCommand,
    DeleteObjectsCommand,
    HeadBucketCommand,
    ListObjectsV2Command,
    S3Client,
} from '@aws-sdk/client-s3';

export function s3() {
    return new S3Client({
        region: 'us-east-1',
        endpoint: process.env.E2E_S3_ENDPOINT,
        forcePathStyle: true,
        credentials: { accessKeyId: 'test', secretAccessKey: 'test' },
    });
}

/** Migrates a fresh, local-only database, empties the e2e bucket, and empties the mailbox. */
export default async function globalSetup() {
    const url = new URL(process.env.E2E_DATABASE_URL!);
    // `db` is the disposable tmpfs database of the homelab compose run.
    if (!['127.0.0.1', 'localhost', '::1', 'db'].includes(url.hostname) || !url.pathname.endsWith('_e2e')) {
        throw new Error('Refusing to reset a database that is not a local *_e2e database.');
    }
    const bucket = process.env.E2E_S3_BUCKET!;
    if (!bucket.endsWith('-e2e')) throw new Error('Refusing to empty a bucket that is not an *-e2e bucket.');

    // Locally the suite migrates its own database; on homelab the compose `migrate` service has.
    if (process.env.E2E_BINARY) {
        execFileSync(process.env.E2E_BINARY, ['migrate:fresh', '--force'], {
            env: { ...process.env, DATABASE_URL: url.toString(), APP_ENV: 'local' },
            stdio: 'inherit',
        });
    }

    const client = s3();
    try {
        await client.send(new HeadBucketCommand({ Bucket: bucket }));
    } catch {
        await client.send(new CreateBucketCommand({ Bucket: bucket }));
    }
    for (;;) {
        const page = await client.send(new ListObjectsV2Command({ Bucket: bucket }));
        const keys = (page.Contents ?? []).map((object) => ({ Key: object.Key! }));
        if (keys.length === 0) break;
        await client.send(new DeleteObjectsCommand({ Bucket: bucket, Delete: { Objects: keys } }));
    }

    const outbox = process.env.E2E_OUTBOX ?? '../.playwright/outbox';
    rmSync(outbox, { recursive: true, force: true });
    mkdirSync(outbox, { recursive: true });
    // On homelab the app writes here as another user (uid 10001).
    chmodSync(outbox, 0o777);
}
