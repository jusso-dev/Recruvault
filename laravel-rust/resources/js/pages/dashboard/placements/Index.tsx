import { Link } from '@inertiajs/react';
import { Download, Handshake } from 'lucide-react';

import { ActionForm } from '@/components/action-form';
import { AppShell, type Shell } from '@/components/app-shell';
import { PlacementAlerts } from '@/components/placement-alerts';
import { Badge, Button, Card, CardContent, CardHeader, CardTitle, Input, Label, Select } from '@/components/ui';
import {
    ENGAGEMENT_LABELS,
    formatBasisPoints,
    formatCents,
    formatDate,
    rateUnitLabel,
    type AuState,
    type PlacementAlerts as Alerts,
    type PlacementSummary,
    type Scheme,
} from '@/lib/placements';

interface Row extends PlacementSummary {
    roleTitle: string;
    requestId: string;
    candidate: string | null;
    active: boolean;
}

interface Licence {
    id: string;
    state: AuState;
    code: string;
    licenceNumber: string;
    expiresOn: string;
    daysLeft: number;
}

interface Props {
    shell: Shell;
    placements: Row[];
    register: Licence[];
    schemes: Scheme[];
    alerts: Alerts;
    canManageLicences: boolean;
    canExport: boolean;
}

function terms(row: Row): string {
    if (row.engagementType === 'permanent') {
        return row.salaryCents == null
            ? '—'
            : `${formatCents(row.salaryCents)} salary · ${formatBasisPoints(row.feeBasisPoints)} fee`;
    }
    if (row.payRateCents == null) return '—';
    const margin = row.margin ? ` · margin ${formatBasisPoints(row.margin.basisPoints)}` : '';
    return `${formatCents(row.payRateCents)} ${rateUnitLabel(row.rateUnit)}${margin}`;
}

function expiryBadge(daysLeft: number) {
    if (daysLeft < 0) return <Badge variant="red">Expired</Badge>;
    if (daysLeft <= 60) return <Badge variant="amber">{daysLeft} days left</Badge>;
    return <Badge variant="green">Current</Badge>;
}

export default function PlacementsIndex({
    shell,
    placements,
    register,
    schemes,
    alerts,
    canManageLicences,
    canExport,
}: Props) {
    const licensingStates = schemes.filter((s) => s.licenceRequired);

    return (
        <AppShell title="Placements" shell={shell}>
            <div className="mx-auto max-w-5xl space-y-6">
                <header className="flex flex-col justify-between gap-3 sm:flex-row sm:items-end">
                    <div>
                        <h1 className="text-2xl font-bold">Placements</h1>
                        <p className="mt-1 max-w-2xl text-sm text-stone-500">
                            Engagement type, state labour hire licensing, Same Job Same Pay and agreed rates for each
                            placement. A record opens when an application moves to Placed.
                        </p>
                    </div>
                    {canExport && (
                        <a
                            href="/dashboard/placements/export"
                            className="inline-flex h-10 items-center gap-2 rounded-md border border-stone-300 bg-white px-4 text-sm font-semibold text-stone-800 shadow-sm hover:bg-stone-50 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent"
                        >
                            <Download className="h-4 w-4" aria-hidden />
                            Compliance export (CSV)
                        </a>
                    )}
                </header>

                <PlacementAlerts alerts={alerts} />

                <Card className="overflow-hidden">
                    <CardHeader>
                        <CardTitle>Placement records</CardTitle>
                    </CardHeader>
                    {placements.length === 0 ? (
                        <CardContent className="flex flex-col items-center gap-3 py-10 text-center">
                            <span className="flex h-11 w-11 items-center justify-center rounded-full bg-accent-tint text-accent ring-1 ring-accent-tint-border">
                                <Handshake className="h-5 w-5" aria-hidden />
                            </span>
                            <p className="max-w-md text-sm text-stone-500">
                                No placements yet. Move an application to Placed to open its compliance record.
                            </p>
                        </CardContent>
                    ) : (
                        <div className="overflow-x-auto">
                            <table className="w-full text-left text-sm">
                                <thead className="bg-stone-50 text-xs text-stone-500">
                                    <tr>
                                        <th scope="col" className="px-5 py-2 font-medium">
                                            Placement
                                        </th>
                                        <th scope="col" className="px-3 py-2 font-medium">
                                            Engagement
                                        </th>
                                        <th scope="col" className="px-3 py-2 font-medium">
                                            State
                                        </th>
                                        <th scope="col" className="px-3 py-2 font-medium">
                                            Dates
                                        </th>
                                        <th scope="col" className="px-5 py-2 font-medium">
                                            Terms
                                        </th>
                                    </tr>
                                </thead>
                                <tbody className="divide-y divide-stone-100">
                                    {placements.map((row) => (
                                        <tr key={row.id} className="hover:bg-stone-50">
                                            <td className="px-5 py-3">
                                                <Link
                                                    href={`/dashboard/placements/${row.id}`}
                                                    className="font-semibold text-stone-900 hover:underline focus-visible:outline-2 focus-visible:outline-accent"
                                                >
                                                    {row.roleTitle}
                                                </Link>
                                                <div className="text-xs text-stone-500">
                                                    {row.candidate ?? 'Candidate'}
                                                    {!row.active && ' · ended'}
                                                </div>
                                            </td>
                                            <td className="px-3 py-3 text-stone-700">
                                                {row.engagementType ? (
                                                    ENGAGEMENT_LABELS[row.engagementType]
                                                ) : (
                                                    <Badge variant="amber">Details needed</Badge>
                                                )}
                                            </td>
                                            <td className="px-3 py-3 text-stone-700">
                                                {row.workState?.toUpperCase() ?? '—'}
                                            </td>
                                            <td className="tnum px-3 py-3 text-xs text-stone-600">
                                                {formatDate(row.startDate)} – {formatDate(row.endDate)}
                                            </td>
                                            <td className="tnum px-5 py-3 text-xs text-stone-600">{terms(row)}</td>
                                        </tr>
                                    ))}
                                </tbody>
                            </table>
                        </div>
                    )}
                </Card>

                <Card>
                    <CardHeader>
                        <CardTitle>Labour hire licence register</CardTitle>
                        <p className="mt-1 text-xs text-stone-500">
                            {licensingStates.map((s) => s.code).join(', ')} license labour hire providers. A host that
                            uses an unlicensed provider commits an offence. Placements in these states take their
                            licence number from this register, and owners and admins get reminders 60, 30 and 7 days
                            before a licence expires.
                        </p>
                    </CardHeader>
                    <CardContent className="space-y-4">
                        {register.length === 0 ? (
                            <p className="text-sm text-stone-500">No licences recorded.</p>
                        ) : (
                            <ul className="divide-y divide-stone-100">
                                {register.map((licence) => (
                                    <li
                                        key={licence.id}
                                        className="flex flex-wrap items-center justify-between gap-3 py-2 text-sm"
                                    >
                                        <div className="min-w-0">
                                            <span className="font-semibold">{licence.code}</span>
                                            <span className="ml-3 font-mono text-stone-700">
                                                {licence.licenceNumber}
                                            </span>
                                            <span className="tnum ml-3 text-xs text-stone-500">
                                                expires {formatDate(licence.expiresOn)}
                                            </span>
                                        </div>
                                        <div className="flex items-center gap-2">
                                            {expiryBadge(licence.daysLeft)}
                                            {canManageLicences && (
                                                <ActionForm
                                                    action={`/dashboard/labour-hire-licences/${licence.id}`}
                                                    method="delete"
                                                    confirm={{
                                                        title: `Remove the ${licence.code} licence?`,
                                                        body: 'Placements keep the licence number they recorded. New placements in this state will need the number entered by hand.',
                                                        confirmLabel: 'Remove licence',
                                                    }}
                                                >
                                                    <Button
                                                        type="submit"
                                                        variant="ghost"
                                                        size="sm"
                                                        aria-label={`Remove ${licence.code} licence`}
                                                    >
                                                        Remove
                                                    </Button>
                                                </ActionForm>
                                            )}
                                        </div>
                                    </li>
                                ))}
                            </ul>
                        )}

                        {canManageLicences && (
                            <ActionForm
                                action="/dashboard/labour-hire-licences"
                                resetOnSuccess
                                className="grid gap-3 border-t border-stone-100 pt-4 sm:grid-cols-[120px_minmax(0,1fr)_170px_auto] sm:items-end"
                            >
                                <div>
                                    <Label htmlFor="licence-state">State</Label>
                                    <Select id="licence-state" name="state" defaultValue={licensingStates[0]?.state}>
                                        {schemes.map((s) => (
                                            <option key={s.state} value={s.state}>
                                                {s.code}
                                                {s.licenceRequired ? '' : ' (no scheme)'}
                                            </option>
                                        ))}
                                    </Select>
                                </div>
                                <div>
                                    <Label htmlFor="licence-number">Licence number</Label>
                                    <Input id="licence-number" name="licence_number" maxLength={64} required />
                                </div>
                                <div>
                                    <Label htmlFor="licence-expiry">Expiry date</Label>
                                    <Input id="licence-expiry" name="expires_on" type="date" required />
                                </div>
                                <Button type="submit" variant="secondary">
                                    Save licence
                                </Button>
                            </ActionForm>
                        )}
                    </CardContent>
                </Card>
            </div>
        </AppShell>
    );
}
