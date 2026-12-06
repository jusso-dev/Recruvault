import { Link, router } from '@inertiajs/react';
import { ArrowLeft, Lock } from 'lucide-react';

import { ActionForm } from '@/components/action-form';
import { AppShell, type Shell } from '@/components/app-shell';
import { Badge, Button, Card, CardContent, CardHeader, CardTitle, Input, Label, Select } from '@/components/ui';
import { formatDay, timesheetStatusBadge, timesheetStatusLabel, type TimesheetStatus } from '@/lib/timesheets';

interface Day {
    date: string;
    quantity: number;
    note: string | null;
}

interface Revision {
    id: string;
    revision: number;
    status: TimesheetStatus;
    total: number;
    days: Day[];
    submittedAt: string | null;
    approvedAt: string | null;
    decisions: { decision: 'approved' | 'queried'; decidedAt: string; comment: string | null }[];
}

interface Props {
    shell: Shell;
    setupId: string;
    roleTitle: string;
    unit: 'hours' | 'days';
    dailyMax: number;
    expectedQuantity: number | null;
    period: { end: string; start: string; label: string; dates: string[]; ended: boolean };
    periods: { end: string; label: string }[];
    revisions: Revision[];
}

function formatWhen(value: string | null): string {
    return value
        ? new Date(value).toLocaleString('en-AU', {
              day: 'numeric',
              month: 'short',
              hour: 'numeric',
              minute: '2-digit',
          })
        : '';
}

export default function TimesheetPeriod({
    shell,
    setupId,
    roleTitle,
    unit,
    dailyMax,
    expectedQuantity,
    period,
    periods,
    revisions,
}: Props) {
    const current = revisions[0];
    const editable = !current || current.status === 'draft' || current.status === 'queried';
    const base = `/timesheets/${setupId}/${period.end}`;
    const latestQuery = current?.status === 'queried' ? current.decisions.find((d) => d.decision === 'queried') : null;
    const dayFor = (date: string) => current?.days.find((d) => d.date === date);

    return (
        <AppShell title={`Timesheet ${period.label}`} shell={shell}>
            <div className="mx-auto max-w-3xl space-y-6">
                <header className="space-y-3">
                    <Link
                        href="/timesheets"
                        className="inline-flex items-center gap-1 text-sm text-accent hover:underline"
                    >
                        <ArrowLeft className="h-4 w-4" aria-hidden />
                        All timesheets
                    </Link>
                    <div className="flex flex-wrap items-end justify-between gap-3">
                        <div>
                            <h1 className="text-[1.6rem] font-semibold tracking-[-0.03em] text-stone-950">
                                {roleTitle}
                            </h1>
                            <p className="mt-1 text-sm text-stone-500">{period.label}</p>
                        </div>
                        <div className="w-56">
                            <Label htmlFor="period">Period</Label>
                            <Select
                                id="period"
                                value={period.end}
                                onChange={(event) =>
                                    router.get(`/timesheets/${setupId}`, { period: event.target.value })
                                }
                            >
                                {periods.map((p) => (
                                    <option key={p.end} value={p.end}>
                                        {p.label}
                                    </option>
                                ))}
                            </Select>
                        </div>
                    </div>
                </header>

                {latestQuery && (
                    <div role="status" className="rounded-lg border border-amber-200 bg-amber-50 p-4 text-sm">
                        <p className="font-semibold text-amber-900">Your approver queried this timesheet</p>
                        <p className="mt-1 whitespace-pre-line text-amber-900">{latestQuery.comment}</p>
                        <p className="mt-2 text-xs text-amber-800">Correct it below and submit it again.</p>
                    </div>
                )}

                <Card>
                    <CardHeader className="flex flex-row items-center justify-between gap-3">
                        <CardTitle>
                            {current ? `Revision ${current.revision}` : 'New timesheet'}
                            <span className="ml-2 font-normal text-stone-500">in {unit}</span>
                        </CardTitle>
                        {current && (
                            <Badge variant={timesheetStatusBadge(current.status)}>
                                {timesheetStatusLabel(current.status)}
                            </Badge>
                        )}
                    </CardHeader>
                    <CardContent>
                        {editable ? (
                            <ActionForm action={base} method="put" className="space-y-4">
                                <table className="w-full text-sm">
                                    <caption className="sr-only">Time for each day of the period</caption>
                                    <thead>
                                        <tr className="text-left text-xs text-stone-500">
                                            <th scope="col" className="pb-2 font-medium">
                                                Day
                                            </th>
                                            <th scope="col" className="pb-2 font-medium">
                                                {unit === 'hours' ? 'Hours' : 'Days'}
                                            </th>
                                            <th scope="col" className="pb-2 font-medium">
                                                Note (optional)
                                            </th>
                                        </tr>
                                    </thead>
                                    <tbody>
                                        {period.dates.map((date, index) => {
                                            const day = dayFor(date);
                                            return (
                                                <tr key={date}>
                                                    <th scope="row" className="py-1 pr-3 text-left font-normal">
                                                        <input
                                                            type="hidden"
                                                            name={`days[${index}][date]`}
                                                            value={date}
                                                        />
                                                        <label htmlFor={`q-${date}`}>{formatDay(date)}</label>
                                                    </th>
                                                    <td className="w-28 py-1 pr-3">
                                                        <Input
                                                            id={`q-${date}`}
                                                            name={`days[${index}][quantity]`}
                                                            type="number"
                                                            inputMode="decimal"
                                                            min={0}
                                                            max={dailyMax}
                                                            step={unit === 'hours' ? 0.25 : 0.5}
                                                            defaultValue={day && day.quantity > 0 ? day.quantity : ''}
                                                            className="tnum"
                                                        />
                                                    </td>
                                                    <td className="py-1">
                                                        <Input
                                                            name={`days[${index}][note]`}
                                                            aria-label={`Note for ${formatDay(date)}`}
                                                            maxLength={500}
                                                            defaultValue={day?.note ?? ''}
                                                        />
                                                    </td>
                                                </tr>
                                            );
                                        })}
                                    </tbody>
                                </table>
                                <div className="flex flex-wrap items-center justify-between gap-3">
                                    <p className="text-xs text-stone-500">
                                        {current ? `Saved total: ${current.total} ${unit}` : 'Not saved yet'}
                                        {expectedQuantity != null && ` · expected about ${expectedQuantity} ${unit}`}
                                    </p>
                                    <Button type="submit" variant="secondary">
                                        Save draft
                                    </Button>
                                </div>
                            </ActionForm>
                        ) : (
                            <ReadOnlyDays revision={current} unit={unit} />
                        )}
                    </CardContent>
                </Card>

                {current && editable && (
                    <ActionForm action={`${base}/submission`} className="flex flex-wrap items-center gap-3">
                        <Button type="submit" variant="accent" disabled={current.total <= 0}>
                            Submit for approval
                        </Button>
                        <p className="text-xs text-stone-500">
                            Save your draft first. Your approver is emailed a link to approve or query it.
                        </p>
                    </ActionForm>
                )}

                {current?.status === 'approved' && (
                    <div className="flex flex-wrap items-start gap-3 rounded-lg border border-stone-200 bg-stone-50 p-4">
                        <Lock className="mt-0.5 h-4 w-4 text-stone-500" aria-hidden />
                        <div className="flex-1 text-sm text-stone-600">
                            Approved {formatWhen(current.approvedAt)} and locked. If something is wrong, start a
                            correction. It needs approval again, and this version stays on record.
                        </div>
                        <ActionForm action={`${base}/revisions`}>
                            <Button type="submit" variant="secondary" size="sm">
                                Start a correction
                            </Button>
                        </ActionForm>
                    </div>
                )}

                {revisions.length > 1 && (
                    <Card>
                        <CardHeader>
                            <CardTitle>Earlier revisions</CardTitle>
                        </CardHeader>
                        <CardContent className="space-y-4">
                            {revisions.slice(1).map((revision) => (
                                <div key={revision.id}>
                                    <p className="text-sm font-medium text-stone-800">
                                        Revision {revision.revision} · {timesheetStatusLabel(revision.status)} ·{' '}
                                        {revision.total} {unit}
                                    </p>
                                    <ReadOnlyDays revision={revision} unit={unit} compact />
                                </div>
                            ))}
                        </CardContent>
                    </Card>
                )}
            </div>
        </AppShell>
    );
}

function ReadOnlyDays({ revision, unit, compact }: { revision: Revision; unit: string; compact?: boolean }) {
    return (
        <ul className={compact ? 'mt-1 text-xs text-stone-500' : 'divide-y divide-stone-100 text-sm'}>
            {revision.days.map((day) => (
                <li key={day.date} className={compact ? '' : 'flex justify-between gap-3 py-2'}>
                    <span>
                        {formatDay(day.date)}
                        {day.note && <span className="ml-2 text-stone-500">{day.note}</span>}
                    </span>
                    <span className="tnum">
                        {compact ? ': ' : ''}
                        {day.quantity} {unit}
                    </span>
                </li>
            ))}
            {revision.days.length === 0 && <li className="py-2 text-stone-500">No time recorded.</li>}
        </ul>
    );
}
