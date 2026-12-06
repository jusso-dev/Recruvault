import { Form } from '@inertiajs/react';
import { AlertTriangle, Download } from 'lucide-react';
import { useState, type ReactNode } from 'react';

import { ActionForm } from '@/components/action-form';
import { AppShell, type Shell } from '@/components/app-shell';
import { FieldError } from '@/components/field-error';
import { Badge, Button, Card, CardContent, CardHeader, CardTitle, Input, Label, Select } from '@/components/ui';
import { WEEKDAYS } from '@/lib/timesheets';

interface Item {
    setupId: string;
    submissionId: string;
    requestId: string;
    contractor: string;
    roleTitle: string;
    periodEnd: string;
    period: string;
    unit: 'hours' | 'days';
    timesheetId?: string;
    revision?: number;
    total?: string;
    overExpected?: boolean;
    daysOverdue?: number;
    ageDays?: number;
    escalated?: boolean;
    linkExpired?: boolean;
}

interface Setup {
    setupId: string;
    submissionId: string;
    contractor: string;
    roleTitle: string;
    approverName: string;
    approverEmail: string;
    periodEndWeekday: number;
    unit: 'hours' | 'days';
    expectedQuantity: number | null;
    startsOn: string;
}

interface Ready {
    submissionId: string;
    requestId: string;
    roleTitle: string;
    contractor: string | null;
    hasAccount: boolean;
}

interface Props {
    shell: Shell;
    canManage: boolean;
    approverReminderDays: number;
    board: {
        missing: Item[];
        awaiting: Item[];
        queried: Item[];
        approvedThisWeek: Item[];
        ready: Ready[];
        configured: Setup[];
        exportPeriods: { periodEnd: string; label: string }[];
    };
}

function Section({ title, count, children }: { title: string; count: number; children: ReactNode }) {
    return (
        <Card>
            <CardHeader className="flex flex-row items-center justify-between gap-3">
                <CardTitle>{title}</CardTitle>
                <Badge>{count}</Badge>
            </CardHeader>
            <CardContent className="p-0">{children}</CardContent>
        </Card>
    );
}

function Empty({ children }: { children: ReactNode }) {
    return <p className="px-5 py-4 text-sm text-stone-500">{children}</p>;
}

function Row({ item, detail, control }: { item: Item; detail: ReactNode; control?: ReactNode }) {
    return (
        <li className="flex items-center gap-3 px-5 py-3 text-sm">
            {control}
            <div className="min-w-0 flex-1">
                <p className="font-medium text-stone-900">
                    {item.contractor || 'Contractor'} · {item.roleTitle}
                </p>
                <p className="mt-0.5 text-xs text-stone-500">{item.period}</p>
            </div>
            <div className="text-right text-xs text-stone-600">{detail}</div>
        </li>
    );
}

export default function Timesheets({ shell, canManage, approverReminderDays, board }: Props) {
    const [selected, setSelected] = useState<string[]>([]);
    const [exportPeriod, setExportPeriod] = useState(board.exportPeriods[0]?.periodEnd ?? '');
    const toggle = (key: string) =>
        setSelected((list) => (list.includes(key) ? list.filter((k) => k !== key) : [...list, key]));
    const checkbox = (key: string, label: string) =>
        canManage ? (
            <input
                type="checkbox"
                aria-label={`Select ${label}`}
                checked={selected.includes(key)}
                onChange={() => toggle(key)}
            />
        ) : undefined;

    return (
        <AppShell title="Timesheets" shell={shell}>
            <div className="mx-auto max-w-5xl space-y-6">
                <header className="flex flex-wrap items-end justify-between gap-4">
                    <div>
                        <p className="text-sm font-medium text-accent">Contract placements</p>
                        <h1 className="mt-1 text-[1.9rem] font-semibold tracking-[-0.035em] text-stone-950">
                            Timesheets
                        </h1>
                        <p className="mt-2 max-w-2xl text-sm leading-6 text-stone-500">
                            Contractors submit time, and client approvers approve it from an emailed link without an
                            account. Export approved quantities for your payroll or invoicing system. Recruvault never
                            handles rates or pay.
                        </p>
                    </div>
                    {board.exportPeriods.length > 0 && (
                        <div className="flex items-end gap-2">
                            <div>
                                <Label htmlFor="export-period">Approved hours for</Label>
                                <Select
                                    id="export-period"
                                    value={exportPeriod}
                                    onChange={(event) => setExportPeriod(event.target.value)}
                                >
                                    {board.exportPeriods.map((p) => (
                                        <option key={p.periodEnd} value={p.periodEnd}>
                                            {p.label}
                                        </option>
                                    ))}
                                </Select>
                            </div>
                            <a
                                href={`/dashboard/timesheets/export?period=${exportPeriod}`}
                                className="inline-flex h-10 items-center gap-2 rounded-md border border-stone-300 bg-white px-4 text-sm font-semibold text-stone-800 shadow-sm hover:bg-stone-50 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent"
                            >
                                <Download className="h-4 w-4" aria-hidden />
                                CSV
                            </a>
                        </div>
                    )}
                </header>

                {canManage && selected.length > 0 && (
                    <ActionForm
                        action="/dashboard/timesheets/reminders"
                        className="sticky top-2 z-10 flex items-center justify-between gap-3 rounded-lg border border-stone-200 bg-white p-3 shadow-sm"
                    >
                        {selected.map((key) =>
                            key.startsWith('a:') ? (
                                <input key={key} type="hidden" name="awaiting[]" value={key.slice(2)} />
                            ) : (
                                <input key={key} type="hidden" name="missing[]" value={key.slice(2)} />
                            ),
                        )}
                        <span className="text-sm text-stone-700">{selected.length} selected</span>
                        <div className="flex gap-2">
                            <Button type="button" variant="ghost" size="sm" onClick={() => setSelected([])}>
                                Clear
                            </Button>
                            <Button type="submit" size="sm">
                                Send reminder
                            </Button>
                        </div>
                    </ActionForm>
                )}

                <div className="grid gap-6 lg:grid-cols-2">
                    <Section title="Missing" count={board.missing.length}>
                        {board.missing.length === 0 ? (
                            <Empty>Every ended period has been submitted.</Empty>
                        ) : (
                            <ul className="divide-y divide-stone-100">
                                {board.missing.map((item) => {
                                    const key = `m:${item.setupId}:${item.periodEnd}`;
                                    return (
                                        <Row
                                            key={key}
                                            item={item}
                                            control={checkbox(key, `${item.contractor} ${item.period}`)}
                                            detail={`${item.daysOverdue ?? 0} days overdue`}
                                        />
                                    );
                                })}
                            </ul>
                        )}
                    </Section>

                    <Section title="Awaiting approval" count={board.awaiting.length}>
                        {board.awaiting.length === 0 ? (
                            <Empty>Nothing is waiting on an approver.</Empty>
                        ) : (
                            <ul className="divide-y divide-stone-100">
                                {board.awaiting.map((item) => {
                                    const key = `a:${item.timesheetId}`;
                                    return (
                                        <Row
                                            key={key}
                                            item={item}
                                            control={checkbox(key, `${item.contractor} ${item.period}`)}
                                            detail={
                                                <>
                                                    <span className="tnum block">{item.total}</span>
                                                    <span
                                                        className={
                                                            item.escalated
                                                                ? 'inline-flex items-center gap-1 font-medium text-red-800'
                                                                : ''
                                                        }
                                                    >
                                                        {item.escalated && (
                                                            <AlertTriangle className="h-3.5 w-3.5" aria-hidden />
                                                        )}
                                                        {item.ageDays} days
                                                        {item.linkExpired ? ', link expired' : ''}
                                                        {item.escalated && (
                                                            <span className="sr-only">, needs follow-up</span>
                                                        )}
                                                    </span>
                                                </>
                                            }
                                        />
                                    );
                                })}
                            </ul>
                        )}
                        {board.awaiting.some((i) => i.escalated) && (
                            <p className="border-t border-stone-100 px-5 py-3 text-xs text-stone-500">
                                Flagged items have had both automatic approver reminders (after {approverReminderDays}{' '}
                                days). Follow up with the client directly.
                            </p>
                        )}
                    </Section>

                    <Section title="Queried" count={board.queried.length}>
                        {board.queried.length === 0 ? (
                            <Empty>No open queries.</Empty>
                        ) : (
                            <ul className="divide-y divide-stone-100">
                                {board.queried.map((item) => (
                                    <Row key={item.timesheetId} item={item} detail="Back with the contractor" />
                                ))}
                            </ul>
                        )}
                    </Section>

                    <Section title="Approved this week" count={board.approvedThisWeek.length}>
                        {board.approvedThisWeek.length === 0 ? (
                            <Empty>No approvals yet this week.</Empty>
                        ) : (
                            <ul className="divide-y divide-stone-100">
                                {board.approvedThisWeek.map((item) => (
                                    <Row
                                        key={item.timesheetId}
                                        item={item}
                                        detail={
                                            <>
                                                <span className="tnum block">{item.total}</span>
                                                {item.revision && item.revision > 1 && `Revision ${item.revision}`}
                                                {item.overExpected && (
                                                    <span className="block text-amber-800">Above expected</span>
                                                )}
                                            </>
                                        }
                                    />
                                ))}
                            </ul>
                        )}
                    </Section>
                </div>

                {canManage && (
                    <Card>
                        <CardHeader>
                            <CardTitle>Set up timesheets</CardTitle>
                            <p className="mt-1 text-xs text-stone-500">
                                For placed applications. The approver&apos;s details are encrypted and only used to
                                email approval links.
                            </p>
                        </CardHeader>
                        <CardContent className="space-y-4">
                            {board.ready.length === 0 && board.configured.length === 0 && (
                                <p className="text-sm text-stone-500">
                                    No placed applications yet. Move an application to Placed to set up timesheets.
                                </p>
                            )}
                            {board.ready.map((ready) => (
                                <SetupForm
                                    key={ready.submissionId}
                                    submissionId={ready.submissionId}
                                    heading={`${ready.contractor ?? 'Contractor'} · ${ready.roleTitle}`}
                                    disabledReason={
                                        ready.hasAccount
                                            ? null
                                            : 'The contractor applied without a Recruvault account, so they have nowhere to enter time. Ask them to create a job seeker account with the same email.'
                                    }
                                />
                            ))}
                            {board.configured.map((setup) => (
                                <SetupForm
                                    key={setup.setupId}
                                    submissionId={setup.submissionId}
                                    heading={`${setup.contractor} · ${setup.roleTitle}`}
                                    existing={setup}
                                />
                            ))}
                        </CardContent>
                    </Card>
                )}
            </div>
        </AppShell>
    );
}

function SetupForm({
    submissionId,
    heading,
    existing,
    disabledReason,
}: {
    submissionId: string;
    heading: string;
    existing?: Setup;
    disabledReason?: string | null;
}) {
    const [open, setOpen] = useState(false);
    const id = (name: string) => `${submissionId}-${name}`;
    return (
        <div className="rounded-md border border-stone-200">
            <div className="flex items-center justify-between gap-3 px-4 py-3">
                <div>
                    <p className="text-sm font-medium text-stone-900">{heading}</p>
                    <p className="text-xs text-stone-500">
                        {existing
                            ? `Approver ${existing.approverName} (${existing.approverEmail}) · ${existing.unit}`
                            : (disabledReason ?? 'Timesheets not set up')}
                    </p>
                </div>
                {!disabledReason && (
                    <Button type="button" variant="secondary" size="sm" onClick={() => setOpen((v) => !v)}>
                        {open ? 'Close' : existing ? 'Edit' : 'Enable timesheets'}
                    </Button>
                )}
            </div>
            {open && (
                <Form
                    action={`/dashboard/submissions/${submissionId}/timesheet-setup`}
                    method="put"
                    options={{ preserveScroll: true }}
                    onSuccess={() => setOpen(false)}
                    className="grid gap-3 border-t border-stone-100 p-4 sm:grid-cols-2"
                >
                    {({ errors, processing }) => (
                        <>
                            <div>
                                <Label htmlFor={id('name')}>Approver name</Label>
                                <Input
                                    id={id('name')}
                                    name="approver_name"
                                    required
                                    maxLength={120}
                                    defaultValue={existing?.approverName}
                                />
                                <FieldError message={errors.approver_name} />
                            </div>
                            <div>
                                <Label htmlFor={id('email')}>Approver email</Label>
                                <Input
                                    id={id('email')}
                                    name="approver_email"
                                    type="email"
                                    required
                                    defaultValue={existing?.approverEmail}
                                />
                                <FieldError message={errors.approver_email} />
                            </div>
                            <div>
                                <Label htmlFor={id('weekday')}>Week ends on</Label>
                                <Select
                                    id={id('weekday')}
                                    name="period_end_weekday"
                                    defaultValue={String(existing?.periodEndWeekday ?? 7)}
                                >
                                    {WEEKDAYS.map((d) => (
                                        <option key={d.value} value={d.value}>
                                            {d.label}
                                        </option>
                                    ))}
                                </Select>
                            </div>
                            <div>
                                <Label htmlFor={id('unit')}>Record time in</Label>
                                <Select id={id('unit')} name="unit" defaultValue={existing?.unit ?? 'hours'}>
                                    <option value="hours">Hours</option>
                                    <option value="days">Days</option>
                                </Select>
                            </div>
                            <div>
                                <Label htmlFor={id('expected')}>Expected per week (optional)</Label>
                                <Input
                                    id={id('expected')}
                                    name="expected_quantity"
                                    type="number"
                                    min={0}
                                    step={0.25}
                                    defaultValue={existing?.expectedQuantity ?? ''}
                                />
                            </div>
                            <div>
                                <Label htmlFor={id('starts')}>First day</Label>
                                <Input
                                    id={id('starts')}
                                    name="starts_on"
                                    type="date"
                                    defaultValue={existing?.startsOn}
                                />
                            </div>
                            <div className="sm:col-span-2">
                                <Button type="submit" disabled={processing}>
                                    Save timesheet settings
                                </Button>
                            </div>
                        </>
                    )}
                </Form>
            )}
        </div>
    );
}
