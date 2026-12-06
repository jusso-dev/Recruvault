import { Link } from '@inertiajs/react';

import { AppShell, type Shell } from '@/components/app-shell';
import { Badge, Card, CardContent, CardHeader, CardTitle } from '@/components/ui';
import { timesheetStatusBadge, timesheetStatusLabel, type TimesheetStatus } from '@/lib/timesheets';

interface Period {
    periodEnd: string;
    periodStart: string;
    label: string;
    status: TimesheetStatus | null;
    revision: number | null;
    total: number | null;
    ended: boolean;
    current: boolean;
}

interface Placement {
    setupId: string;
    submissionId: string;
    roleTitle: string;
    orgName: string;
    unit: 'hours' | 'days';
    expectedQuantity: number | null;
    periods: Period[];
}

export default function Timesheets({ shell, placements }: { shell: Shell; placements: Placement[] }) {
    return (
        <AppShell title="Timesheets" shell={shell}>
            <div className="mx-auto max-w-4xl space-y-6">
                <header>
                    <h1 className="text-[1.9rem] font-semibold tracking-[-0.035em] text-stone-950">Timesheets</h1>
                    <p className="mt-2 max-w-3xl text-sm leading-6 text-stone-500">
                        Record your time for each period and submit it for your client&apos;s approval. Recruvault
                        captures and approves time only. Your agency handles pay.
                    </p>
                </header>

                {placements.length === 0 ? (
                    <Card>
                        <CardContent>
                            <p className="text-sm leading-6 text-stone-500">
                                No timesheets yet. When your agency sets up timesheets for a placement, it will appear
                                here.
                            </p>
                        </CardContent>
                    </Card>
                ) : (
                    placements.map((placement) => (
                        <Card key={placement.setupId}>
                            <CardHeader>
                                <CardTitle>{placement.roleTitle}</CardTitle>
                                <p className="mt-0.5 text-xs text-stone-500">
                                    {placement.orgName} · recorded in {placement.unit}
                                    {placement.expectedQuantity != null &&
                                        ` · about ${placement.expectedQuantity} ${placement.unit} a week`}
                                </p>
                            </CardHeader>
                            <CardContent className="p-0">
                                <ul className="divide-y divide-stone-100">
                                    {placement.periods.map((period) => {
                                        const status = period.status ?? (period.ended ? 'missing' : 'not_started');
                                        return (
                                            <li key={period.periodEnd}>
                                                <Link
                                                    href={`/timesheets/${placement.setupId}?period=${period.periodEnd}`}
                                                    className="flex items-center justify-between gap-3 px-5 py-3 text-sm hover:bg-stone-50 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-accent"
                                                >
                                                    <span>
                                                        <span className="font-medium text-stone-900">
                                                            {period.label}
                                                        </span>
                                                        {period.current && (
                                                            <span className="ml-2 text-xs text-stone-500">
                                                                This period
                                                            </span>
                                                        )}
                                                    </span>
                                                    <span className="flex items-center gap-3">
                                                        {period.total != null && (
                                                            <span className="tnum text-xs text-stone-500">
                                                                {period.total} {placement.unit}
                                                            </span>
                                                        )}
                                                        <Badge variant={timesheetStatusBadge(status)}>
                                                            {timesheetStatusLabel(status)}
                                                            {period.revision != null &&
                                                                period.revision > 1 &&
                                                                ` · rev ${period.revision}`}
                                                        </Badge>
                                                    </span>
                                                </Link>
                                            </li>
                                        );
                                    })}
                                </ul>
                            </CardContent>
                        </Card>
                    ))
                )}
            </div>
        </AppShell>
    );
}
