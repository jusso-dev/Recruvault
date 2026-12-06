import { Link } from '@inertiajs/react';

import { ActionForm } from '@/components/action-form';
import { AppShell, type Shell } from '@/components/app-shell';
import {
    Badge,
    Button,
    Card,
    CardContent,
    CardHeader,
    CardTitle,
    Input,
    Label,
    Select,
    statusBadgeVariant,
} from '@/components/ui';
import { applicationStatusLabel } from '@/lib/application-status';
import { formatSalaryRange, roleMetadataLabel } from '@/lib/role-metadata';
import { TriageCriteria, TriageTabs, type Triage, type TriageFilter } from '@/components/triage';

interface Props {
    shell: Shell;
    role: {
        id: string;
        title: string;
        status: string;
        location: string | null;
        employmentType: string | null;
        workArrangement: string | null;
        salaryMin: number | null;
        salaryMax: number | null;
        salaryPeriod: string | null;
        expiresAt: string | null;
        listed: boolean;
    };
    fields: { id: string; key: string; label: string; sensitive: boolean; required: boolean }[];
    submissions: {
        id: string;
        status: string;
        responderEmail: string | null;
        submittedAt: string | null;
        purged: boolean;
        triage?: Triage | null;
        openSignals: number;
    }[];
    deliveries: {
        id: string;
        accessTokenId: string;
        channel: string;
        recipient: string;
        status: string;
        revoked: boolean;
        consumed: boolean;
    }[];
    canSend: boolean;
    canExport: boolean;
    triageFilter: TriageFilter;
    triageCounts: { all: number; meets: number; missing: number };
    mustHaves: { minClearance: string | null };
    clearanceOptions: { code: string; label: string }[];
}

export default function ShowRole({
    shell,
    role,
    fields,
    submissions,
    deliveries,
    canSend,
    canExport,
    triageFilter,
    triageCounts,
    mustHaves,
    clearanceOptions,
}: Props) {
    return (
        <AppShell title={role.title} shell={shell}>
            <div className="space-y-6">
                <div className="flex flex-wrap items-center justify-between gap-3">
                    <div>
                        <h1 className="text-2xl font-bold">{role.title}</h1>
                        <div className="mt-1 flex flex-wrap gap-x-3 gap-y-1 text-sm text-stone-500">
                            {role.location && <span>{role.location}</span>}
                            {role.employmentType && <span>{roleMetadataLabel(role.employmentType)}</span>}
                            {role.workArrangement && <span>{roleMetadataLabel(role.workArrangement)}</span>}
                            {formatSalaryRange(role.salaryMin, role.salaryMax, role.salaryPeriod) && (
                                <span>{formatSalaryRange(role.salaryMin, role.salaryMax, role.salaryPeriod)}</span>
                            )}
                            {role.expiresAt && (
                                <span>Expires {new Date(role.expiresAt).toLocaleDateString('en-AU')}</span>
                            )}
                            <span>{role.listed ? 'Listed' : 'Private (link-only)'}</span>
                        </div>
                    </div>
                    <div className="flex items-center gap-2">
                        <Badge variant={statusBadgeVariant(role.status)}>{role.status.replace('_', ' ')}</Badge>
                        {canExport && (
                            <>
                                <a
                                    href={`/dashboard/requests/${role.id}/export?format=csv`}
                                    className="inline-flex h-8 items-center rounded-md border border-stone-300 bg-white px-3 text-xs font-semibold text-stone-800 shadow-sm hover:bg-stone-50"
                                >
                                    Export CSV
                                </a>
                                <a
                                    href={`/dashboard/requests/${role.id}/export?format=json`}
                                    className="inline-flex h-8 items-center rounded-md border border-stone-300 bg-white px-3 text-xs font-semibold text-stone-800 shadow-sm hover:bg-stone-50"
                                >
                                    Export JSON
                                </a>
                            </>
                        )}
                    </div>
                </div>

                <div className="grid gap-6 lg:grid-cols-2">
                    <Card>
                        <CardHeader>
                            <CardTitle>Requested fields</CardTitle>
                        </CardHeader>
                        <CardContent>
                            <ul className="space-y-1 text-sm">
                                {fields.map((f) => (
                                    <li key={f.id} className="flex items-center gap-2">
                                        <span>{f.label}</span>
                                        {f.sensitive && <Badge variant="amber">PII · encrypted</Badge>}
                                        {f.required && <span className="text-xs text-stone-400">required</span>}
                                    </li>
                                ))}
                            </ul>
                        </CardContent>
                    </Card>

                    {canSend && (
                        <Card>
                            <CardHeader>
                                <CardTitle>Send secure link</CardTitle>
                            </CardHeader>
                            <CardContent className="space-y-4">
                                <ActionForm
                                    action={`/dashboard/requests/${role.id}/links`}
                                    resetOnSuccess
                                    className="space-y-3"
                                >
                                    <div>
                                        <Label htmlFor="recipientEmail">Candidate email</Label>
                                        <Input id="recipientEmail" name="recipient_email" type="email" required />
                                    </div>
                                    <div>
                                        <Label htmlFor="recipientPhone">Mobile (optional, E.164 for SMS)</Label>
                                        <Input id="recipientPhone" name="recipient_phone" placeholder="+61400000000" />
                                    </div>
                                    <Button type="submit">Send</Button>
                                </ActionForm>
                                <ActionForm
                                    action={`/dashboard/requests/${role.id}`}
                                    method="patch"
                                    className="flex items-end gap-2"
                                >
                                    <div className="flex-1">
                                        <Label htmlFor="status">Status</Label>
                                        <Select id="status" name="status" defaultValue={role.status}>
                                            <option value="open">Open</option>
                                            <option value="closing_soon">Closing soon</option>
                                            <option value="closed">Closed</option>
                                            <option value="archived">Archived</option>
                                        </Select>
                                    </div>
                                    <Button type="submit" variant="secondary">
                                        Update
                                    </Button>
                                </ActionForm>
                            </CardContent>
                        </Card>
                    )}
                </div>

                <Card>
                    <CardHeader>
                        <CardTitle>Deliveries</CardTitle>
                    </CardHeader>
                    <CardContent>
                        {deliveries.length === 0 ? (
                            <p className="text-sm text-stone-500">Nothing sent yet.</p>
                        ) : (
                            <ul className="divide-y divide-stone-100 text-sm">
                                {deliveries.map((d) => {
                                    const revoked = d.revoked;
                                    const canRevoke = canSend && d.channel === 'email' && !revoked && !d.consumed;
                                    return (
                                        <li key={d.id} className="flex items-center justify-between gap-2 py-2">
                                            <span>
                                                {d.recipient} <span className="text-stone-400">({d.channel})</span>
                                            </span>
                                            <div className="flex items-center gap-2">
                                                {revoked ? (
                                                    <Badge variant="red">revoked</Badge>
                                                ) : (
                                                    <Badge variant={statusBadgeVariant(d.status)}>{d.status}</Badge>
                                                )}
                                                {canRevoke && (
                                                    <ActionForm
                                                        action={`/dashboard/links/${d.accessTokenId}`}
                                                        method="delete"
                                                        confirm={{
                                                            title: 'Revoke this secure link?',
                                                            body: `The link sent to ${d.recipient} stops working straight away and cannot be restored. Send a new link if they still need to respond.`,
                                                            confirmLabel: 'Revoke link',
                                                        }}
                                                    >
                                                        <Button type="submit" variant="secondary" size="sm">
                                                            Revoke
                                                        </Button>
                                                    </ActionForm>
                                                )}
                                            </div>
                                        </li>
                                    );
                                })}
                            </ul>
                        )}
                    </CardContent>
                </Card>

                {canSend && clearanceOptions.length > 0 && (
                    <Card>
                        <CardHeader>
                            <CardTitle>Must-haves</CardTitle>
                        </CardHeader>
                        <CardContent className="space-y-3">
                            <p className="text-sm text-stone-600">
                                Narrow the list to applications that meet the role&apos;s must-haves, from what
                                applicants declared. It&apos;s a filter for review: nobody is rejected, and every
                                application stays one click away.
                            </p>
                            <ActionForm
                                action={`/dashboard/requests/${role.id}/must-haves`}
                                method="put"
                                className="flex items-end gap-2"
                            >
                                <div className="flex-1">
                                    <Label htmlFor="minClearance">Minimum clearance held</Label>
                                    <Select
                                        id="minClearance"
                                        name="min_clearance"
                                        defaultValue={mustHaves.minClearance ?? ''}
                                    >
                                        <option value="">No minimum</option>
                                        {clearanceOptions.map((o) => (
                                            <option key={o.code} value={o.code}>
                                                {o.label} or higher
                                            </option>
                                        ))}
                                    </Select>
                                </div>
                                <Button type="submit" variant="secondary">
                                    Save
                                </Button>
                            </ActionForm>
                        </CardContent>
                    </Card>
                )}

                <Card>
                    <CardHeader className="flex flex-wrap items-center justify-between gap-3">
                        <CardTitle>Submissions</CardTitle>
                        {mustHaves.minClearance && (
                            <TriageTabs roleId={role.id} active={triageFilter} counts={triageCounts} />
                        )}
                    </CardHeader>
                    <CardContent>
                        {submissions.length === 0 ? (
                            <p className="text-sm text-stone-500">
                                {triageFilter === 'all'
                                    ? 'No submissions yet.'
                                    : 'No applications in this view. Choose "All" to see every application.'}
                            </p>
                        ) : (
                            <ul className="divide-y divide-stone-100 text-sm">
                                {submissions.map((s) => (
                                    <li key={s.id} className="flex items-start justify-between gap-3 py-2">
                                        {s.status === 'started' ? (
                                            // A draft is readable only by the responder's link; there
                                            // is nothing to review until it is submitted.
                                            <span className="font-medium text-stone-600">
                                                {s.responderEmail ?? 'Responder'}
                                                <span className="ml-2 text-stone-400">
                                                    in progress, not yet submitted
                                                </span>
                                            </span>
                                        ) : (
                                            <div className="min-w-0">
                                                <Link
                                                    href={`/dashboard/requests/${role.id}/submissions/${s.id}`}
                                                    className="font-medium underline-offset-2 hover:underline"
                                                >
                                                    {s.purged
                                                        ? 'Purged submission'
                                                        : (s.responderEmail ?? 'Submission')}
                                                    <span className="ml-2 text-stone-400">
                                                        {s.submittedAt
                                                            ? new Date(s.submittedAt).toLocaleString('en-AU')
                                                            : 'in progress'}
                                                    </span>
                                                </Link>
                                                <TriageCriteria triage={s.triage} />
                                            </div>
                                        )}
                                        <span className="flex shrink-0 items-center gap-2">
                                            {s.openSignals > 0 && (
                                                <Badge variant="amber" title="Open signals worth checking">
                                                    {s.openSignals} worth checking
                                                </Badge>
                                            )}
                                            <Badge variant={statusBadgeVariant(s.status)}>
                                                {s.status === 'started'
                                                    ? 'In progress'
                                                    : applicationStatusLabel(s.status)}
                                            </Badge>
                                        </span>
                                    </li>
                                ))}
                            </ul>
                        )}
                    </CardContent>
                </Card>
            </div>
        </AppShell>
    );
}
