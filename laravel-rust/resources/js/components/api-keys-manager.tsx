import { Form, usePage } from '@inertiajs/react';

import { ActionForm } from '@/components/action-form';
import { Button, Input } from '@/components/ui';
import {
    CANDIDATE_API_SCOPES,
    CANDIDATE_READ_SCOPES,
    LEGACY_API_SCOPE,
    ORG_API_SCOPES,
    REPORTING_SCOPES,
    SCOPE_DESCRIPTIONS,
} from '@/lib/api-scopes';

export interface ApiKeyRow {
    id: string;
    name: string;
    prefix: string;
    scopes?: string[];
    expiresAt?: string | null;
    lastUsedAt: string | null;
    createdAt: string;
}

const READ_ONLY_DEFAULTS = new Set<string>([...REPORTING_SCOPES, ...CANDIDATE_READ_SCOPES]);

/** Rotation reuses the password and expiry typed into the create form below. */
function rotationFields() {
    const password = (document.getElementById('apiKeyPassword') as HTMLInputElement | null)?.value;
    const ttl = (document.getElementById('ttl_days') as HTMLInputElement | null)?.value;
    return { ...(password ? { password } : {}), ...(ttl ? { ttl_days: ttl } : {}) };
}

export function ApiKeysManager({
    keys,
    scope = 'organisation',
}: {
    keys: ApiKeyRow[];
    scope?: 'organisation' | 'candidate';
}) {
    const created = usePage().flash?.apiKey;
    const base = scope === 'candidate' ? '/integrations/api-keys' : '/dashboard/api-keys';

    return (
        <div className="space-y-4">
            {created && (
                <div className="rounded-md border border-accent-tint-border bg-accent-tint p-3">
                    <p className="text-sm font-medium text-accent">Copy your key now. It will not be shown again.</p>
                    <code className="mt-2 block overflow-x-auto rounded bg-white px-2 py-1.5 font-mono text-xs text-stone-900">
                        {created}
                    </code>
                </div>
            )}

            {keys.length > 0 && (
                <ul className="divide-y divide-stone-100">
                    {keys.map((k) => (
                        <li key={k.id} className="flex items-center justify-between gap-3 py-2 text-sm">
                            <div className="min-w-0">
                                <span className="font-medium text-stone-900">{k.name}</span>
                                <span className="ml-2 font-mono text-xs text-stone-500">{k.prefix}…</span>
                                <span className="ml-2 text-xs text-stone-400">
                                    {k.lastUsedAt
                                        ? `last used ${new Date(k.lastUsedAt).toLocaleDateString('en-AU')}`
                                        : 'never used'}
                                </span>
                                {k.expiresAt && (
                                    <span className="ml-2 text-xs text-stone-400">
                                        expires {new Date(k.expiresAt).toLocaleDateString('en-AU')}
                                    </span>
                                )}
                                {k.scopes && (
                                    <span className="block text-xs text-stone-500">
                                        {k.scopes.includes(LEGACY_API_SCOPE)
                                            ? 'Legacy key: no longer accepted. Create a new scoped key and revoke this one.'
                                            : k.scopes.join(', ')}
                                    </span>
                                )}
                            </div>
                            <div className="flex items-center gap-1">
                                {!k.scopes?.includes(LEGACY_API_SCOPE) && (
                                    <Form
                                        action={`${base}/${k.id}/rotate`}
                                        method="post"
                                        transform={(data) => ({ ...data, ...rotationFields() })}
                                        options={{ preserveScroll: true }}
                                    >
                                        {({ processing }) => (
                                            <Button type="submit" variant="ghost" size="sm" disabled={processing}>
                                                Rotate
                                            </Button>
                                        )}
                                    </Form>
                                )}
                                <ActionForm
                                    action={`${base}/${k.id}`}
                                    method="delete"
                                    confirm={{
                                        title: `Revoke ${k.name}?`,
                                        body: 'Anything using this key stops working straight away.',
                                        confirmLabel: 'Revoke key',
                                    }}
                                >
                                    <Button type="submit" variant="ghost" size="sm">
                                        Revoke
                                    </Button>
                                </ActionForm>
                            </div>
                        </li>
                    ))}
                </ul>
            )}

            <ActionForm action={base} resetOnSuccess className="space-y-3">
                <div>
                    <label htmlFor="apiKeyName" className="mb-1.5 block text-sm font-medium text-stone-700">
                        New key name
                    </label>
                    <Input id="apiKeyName" name="name" placeholder="Codex on my laptop" required />
                </div>
                <fieldset className="space-y-1">
                    <legend className="text-sm font-medium text-stone-700">Scopes</legend>
                    {(scope === 'candidate' ? CANDIDATE_API_SCOPES : ORG_API_SCOPES).map((item) => (
                        <label key={item} className="flex items-center gap-2 text-sm text-stone-700">
                            <input
                                type="checkbox"
                                name="scopes[]"
                                value={item}
                                defaultChecked={READ_ONLY_DEFAULTS.has(item)}
                            />
                            <span className="font-mono text-xs">{item}</span>
                            <span className="text-stone-500">{SCOPE_DESCRIPTIONS[item]}</span>
                        </label>
                    ))}
                </fieldset>
                <div>
                    <label htmlFor="ttl_days" className="mb-1.5 block text-sm font-medium text-stone-700">
                        Expires in days
                    </label>
                    <Input id="ttl_days" name="ttl_days" type="number" min={1} max={365} defaultValue={90} required />
                </div>
                <div>
                    <label htmlFor="apiKeyPassword" className="mb-1.5 block text-sm font-medium text-stone-700">
                        Current password
                    </label>
                    <Input
                        id="apiKeyPassword"
                        name="password"
                        type="password"
                        autoComplete="current-password"
                        placeholder="Not needed if you signed in within 15 minutes"
                    />
                </div>
                <Button type="submit">Create key</Button>
            </ActionForm>
            <p className="text-xs text-stone-500">
                Keys expire, carry only the scopes you check (read-only reporting by default), and cannot exceed your
                live role. Creating or rotating a key needs your password or a sign-in from the last 15 minutes, and an
                unlocked encryption key. The secret is shown once. Treat it like a password. Keys made before scoped
                keys existed are not upgraded and must be replaced.
            </p>
        </div>
    );
}
