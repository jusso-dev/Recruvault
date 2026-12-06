import { ActionForm } from '@/components/action-form';
import { ApiKeysManager, type ApiKeyRow } from '@/components/api-keys-manager';
import { AppShell, type Shell } from '@/components/app-shell';
import { BackupSettings, type BackupConfig, type BackupRun } from '@/components/backup-settings';
import { CourtesySettingsCard, type CourtesySettings } from '@/components/courtesy';
import {
    Badge,
    Button,
    ButtonLink,
    Card,
    CardContent,
    CardHeader,
    CardTitle,
    Input,
    Label,
    Select,
} from '@/components/ui';

interface Props {
    shell: Shell;
    org: {
        name: string;
        retentionDays: number;
        purgeOnClose: boolean;
        senderName: string | null;
        sendingDomain: string | null;
        sendingDomainVerifiedAt: string | null;
    };
    dns: { type: string; name: string; value: string; status: string }[];
    members: { id: string; role: string; name: string; email: string }[];
    invitations: { id: string; email: string; role: string; expiresAt: string }[];
    assignableRoles: string[];
    backup: { config: BackupConfig | null; runs: BackupRun[] } | null;
    canManageApi: boolean;
    keys: ApiKeyRow[];
    courtesy: CourtesySettings;
}

export default function Settings({
    shell,
    org,
    dns,
    members,
    invitations,
    assignableRoles,
    backup,
    canManageApi,
    keys,
    courtesy,
}: Props) {
    return (
        <AppShell title="Organisation settings" shell={shell}>
            <div className="mx-auto max-w-3xl space-y-6">
                <h1 className="text-2xl font-bold">Organisation settings</h1>

                <Card>
                    <CardHeader>
                        <CardTitle>Retention, branding, and sending domain</CardTitle>
                    </CardHeader>
                    <CardContent>
                        <ActionForm action="/dashboard/settings" method="patch" className="space-y-3">
                            <div>
                                <Label htmlFor="retentionDays">
                                    Retention: purge submissions this many days after submission
                                </Label>
                                <Input
                                    id="retentionDays"
                                    name="retention_days"
                                    type="number"
                                    min={1}
                                    max={3650}
                                    defaultValue={org.retentionDays}
                                />
                                <p className="mt-1 text-xs text-stone-500">
                                    Purged data is crypto-shredded and unrecoverable. The audit trail keeps a
                                    metadata-only record.
                                </p>
                            </div>
                            <label className="flex items-center gap-2 text-sm">
                                <input type="checkbox" name="purge_on_close" defaultChecked={org.purgeOnClose} />
                                Purge after the role closes instead (same day count, measured from close)
                            </label>
                            <div>
                                <Label htmlFor="senderName">Email sender display name</Label>
                                <Input
                                    id="senderName"
                                    name="sender_name"
                                    defaultValue={org.senderName ?? ''}
                                    placeholder={org.name}
                                />
                            </div>
                            <div>
                                <Label htmlFor="sendingDomain">Custom sending domain (optional)</Label>
                                <Input
                                    id="sendingDomain"
                                    name="sending_domain"
                                    defaultValue={org.sendingDomain ?? ''}
                                    placeholder="mail.your-agency.com.au"
                                />
                                <p className="mt-1 text-xs text-stone-500">
                                    {org.sendingDomainVerifiedAt
                                        ? `Verified ${new Date(org.sendingDomainVerifiedAt).toLocaleDateString('en-AU')}.`
                                        : 'Requires SPF, DKIM, and DMARC records. Verification is completed in Resend. Until verified, mail goes via the shared Recruvault domain with your display name.'}
                                </p>
                            </div>
                            <Button type="submit">Save settings</Button>
                        </ActionForm>

                        {dns.length > 0 && (
                            <div className="mt-4 space-y-3 border-t border-stone-100 pt-4">
                                <p className="text-sm font-medium">
                                    Add these DNS records to {org.sendingDomain}, then verify
                                </p>
                                <div className="overflow-x-auto">
                                    <table className="w-full text-left text-xs">
                                        <thead className="text-stone-500">
                                            <tr>
                                                <th className="py-1 pr-3">Type</th>
                                                <th className="py-1 pr-3">Name</th>
                                                <th className="py-1 pr-3">Value</th>
                                                <th className="py-1">Status</th>
                                            </tr>
                                        </thead>
                                        <tbody className="font-mono">
                                            {dns.map((r, i) => (
                                                <tr key={i} className="border-t border-stone-100 align-top">
                                                    <td className="py-1 pr-3">{r.type}</td>
                                                    <td className="py-1 pr-3 break-all">{r.name}</td>
                                                    <td className="py-1 pr-3 break-all">{r.value}</td>
                                                    <td className="py-1">
                                                        <Badge variant={r.status === 'verified' ? 'green' : 'default'}>
                                                            {r.status}
                                                        </Badge>
                                                    </td>
                                                </tr>
                                            ))}
                                        </tbody>
                                    </table>
                                </div>
                                <ActionForm action="/dashboard/settings/domain/verify">
                                    <Button type="submit" variant="secondary" size="sm">
                                        Verify DNS now
                                    </Button>
                                </ActionForm>
                            </div>
                        )}
                    </CardContent>
                </Card>

                <Card>
                    <CardHeader>
                        <CardTitle>Reference check questions</CardTitle>
                    </CardHeader>
                    <CardContent className="flex flex-wrap items-center justify-between gap-3 text-sm text-stone-600">
                        <p>Choose the structured questions referees answer for your organisation.</p>
                        <ButtonLink href="/dashboard/settings/reference-questions" variant="secondary" size="sm">
                            Edit questions
                        </ButtonLink>
                    </CardContent>
                </Card>

                <Card>
                    <CardHeader>
                        <CardTitle>Users and roles</CardTitle>
                    </CardHeader>
                    <CardContent className="space-y-4">
                        <ul className="divide-y divide-stone-100">
                            {members.map((m) => (
                                <li key={m.id} className="flex items-center justify-between gap-3 py-2 text-sm">
                                    <div>
                                        <span className="font-medium">{m.name}</span>
                                        <span className="ml-2 text-stone-500">{m.email}</span>
                                    </div>
                                    {m.role === 'owner' ? (
                                        <Badge>owner</Badge>
                                    ) : (
                                        <div className="flex items-center gap-2">
                                            <ActionForm
                                                action={`/dashboard/settings/members/${m.id}`}
                                                method="patch"
                                                className="flex items-center gap-2"
                                            >
                                                <Select
                                                    name="role"
                                                    defaultValue={m.role}
                                                    className="h-8 w-36 text-xs"
                                                    aria-label={`Role for ${m.email}`}
                                                >
                                                    {assignableRoles.map((r) => (
                                                        <option key={r} value={r}>
                                                            {r}
                                                        </option>
                                                    ))}
                                                </Select>
                                                <Button type="submit" variant="secondary" size="sm">
                                                    Change
                                                </Button>
                                            </ActionForm>
                                            <ActionForm
                                                action={`/dashboard/settings/members/${m.id}`}
                                                method="delete"
                                                confirm={{
                                                    title: `Remove ${m.name}?`,
                                                    body: `${m.email} loses access to this organisation straight away and their API keys are revoked. To restore access, send a new invitation.`,
                                                    confirmLabel: 'Remove member',
                                                }}
                                            >
                                                <Button type="submit" variant="ghost" size="sm">
                                                    Remove
                                                </Button>
                                            </ActionForm>
                                        </div>
                                    )}
                                </li>
                            ))}
                        </ul>

                        {invitations.length > 0 && (
                            <div>
                                <h3 className="text-sm font-medium text-stone-700">Pending invitations</h3>
                                <ul className="mt-1 divide-y divide-stone-100">
                                    {invitations.map((invitation) => (
                                        <li
                                            key={invitation.id}
                                            className="flex items-center justify-between gap-3 py-2 text-sm"
                                        >
                                            <div className="min-w-0">
                                                <span className="font-medium">{invitation.email}</span>
                                                <span className="tnum ml-2 text-stone-500">
                                                    {invitation.role} · expires{' '}
                                                    {new Date(invitation.expiresAt).toLocaleDateString('en-AU')}
                                                </span>
                                            </div>
                                            <ActionForm
                                                action={`/dashboard/settings/invitations/${invitation.id}`}
                                                method="delete"
                                                confirm={{
                                                    title: 'Revoke this invitation?',
                                                    body: `The link sent to ${invitation.email} stops working. You can send a new invitation later.`,
                                                    confirmLabel: 'Revoke invitation',
                                                }}
                                            >
                                                <Button
                                                    type="submit"
                                                    variant="ghost"
                                                    size="sm"
                                                    aria-label={`Revoke invitation for ${invitation.email}`}
                                                >
                                                    Revoke
                                                </Button>
                                            </ActionForm>
                                        </li>
                                    ))}
                                </ul>
                            </div>
                        )}

                        <ActionForm
                            action="/dashboard/settings/invitations"
                            resetOnSuccess
                            className="flex items-end gap-2"
                        >
                            <div className="flex-1">
                                <Label htmlFor="email">Invite by email</Label>
                                <Input id="email" name="email" type="email" required autoComplete="off" />
                            </div>
                            <div>
                                <Label htmlFor="role">Role</Label>
                                <Select id="role" name="role" defaultValue="recruiter">
                                    {assignableRoles.map((r) => (
                                        <option key={r} value={r}>
                                            {r}
                                        </option>
                                    ))}
                                </Select>
                            </div>
                            <Button type="submit">Send invitation</Button>
                        </ActionForm>
                        <p className="text-xs text-stone-500">
                            Invitations expire after 7 days and work once. The invitee signs in or creates an account
                            with the invited address, then needs the organisation encryption key from the owner before
                            they can open records. Share it through a separate, trusted channel.
                        </p>
                        <p className="text-xs text-stone-500">
                            Reviewer = read-only, sees only submissions shared with them (suits an end-employer hiring
                            manager). Compliance = read-only across records plus full audit access and deletion powers.
                        </p>
                    </CardContent>
                </Card>

                <CourtesySettingsCard settings={courtesy} />

                {backup && (
                    <Card>
                        <CardHeader>
                            <CardTitle>Nightly encrypted backups</CardTitle>
                        </CardHeader>
                        <CardContent>
                            <BackupSettings config={backup.config} runs={backup.runs} />
                        </CardContent>
                    </Card>
                )}

                {canManageApi && (
                    <Card>
                        <CardHeader>
                            <CardTitle>API keys</CardTitle>
                        </CardHeader>
                        <CardContent>
                            <ApiKeysManager keys={keys} />
                        </CardContent>
                    </Card>
                )}
            </div>
        </AppShell>
    );
}
