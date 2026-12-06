import { useState } from 'react';

import { ActionForm } from '@/components/action-form';
import { AppShell, type Shell } from '@/components/app-shell';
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
import {
    ENGAGEMENT_LABELS,
    SJSP_LABELS,
    STEP_LABELS,
    basisPointsInput,
    centsInput,
    formatBasisPoints,
    formatCents,
    formatDate,
    rateUnitLabel,
    type AuState,
    type EngagementType,
    type MarginStepStatus,
    type PlacementSummary,
    type Scheme,
} from '@/lib/placements';

interface Step {
    id: string;
    effectiveOn: string;
    marginBasisPoints: number;
    status: MarginStepStatus;
    remindedBeforeAt: string | null;
    remindedOnDayAt: string | null;
    appliedAt: string | null;
}

interface Props {
    shell: Shell;
    placement: PlacementSummary;
    steps: Step[];
    roleTitle: string;
    requestId: string;
    candidate: string | null;
    candidateLinked: boolean;
    timesheetsEnabled: boolean;
    canViewTimesheets: boolean;
    register: { state: AuState; licenceNumber: string; expiresOn: string }[];
    schemes: Scheme[];
    today: string;
    canEdit: boolean;
}

const STEP_BADGE: Record<MarginStepStatus, 'default' | 'green' | 'red'> = {
    scheduled: 'default',
    applied: 'green',
    overdue: 'red',
};

/** Whole cents from a typed dollar amount, for the live margin preview only; the server parses again. */
function toCents(value: string): number | null {
    const match = /^\$?\s*(\d[\d,]*)(?:\.(\d{1,2}))?$/.exec(value.trim());
    if (!match) return null;
    return Number(match[1].replace(/,/g, '')) * 100 + Number((match[2] ?? '').padEnd(2, '0'));
}

function MarginPreview({ pay, charge }: { pay: string; charge: string }) {
    const payCents = toCents(pay);
    const chargeCents = toCents(charge);
    if (payCents == null || chargeCents == null || chargeCents <= 0) {
        return <p className="text-sm text-stone-500">Enter both rates to see the margin.</p>;
    }
    const marginCents = chargeCents - payCents;
    const basisPoints = Math.round((marginCents * 10_000) / chargeCents);
    return (
        <p className="tnum text-sm">
            Margin <span className="font-semibold">{formatCents(marginCents)}</span> ·{' '}
            <span className="font-semibold">{formatBasisPoints(basisPoints)}</span> of the charge rate
        </p>
    );
}

function Field({ label, value }: { label: string; value: string }) {
    return (
        <div className="flex justify-between gap-4 py-2 text-sm">
            <dt className="text-stone-600">{label}</dt>
            <dd className="tnum text-right font-medium">{value}</dd>
        </div>
    );
}

export default function ShowPlacement({
    shell,
    placement,
    steps,
    roleTitle,
    requestId,
    candidate,
    candidateLinked,
    timesheetsEnabled,
    canViewTimesheets,
    register,
    schemes,
    today,
    canEdit,
}: Props) {
    const [engagement, setEngagement] = useState<EngagementType | ''>(placement.engagementType ?? '');
    const [workState, setWorkState] = useState<AuState | ''>(placement.workState ?? '');
    const [pay, setPay] = useState(centsInput(placement.payRateCents));
    const [charge, setCharge] = useState(centsInput(placement.chargeRateCents));

    const permanent = engagement === 'permanent';
    const scheme = schemes.find((s) => s.state === workState);
    const needsLicence = Boolean(scheme?.licenceRequired && engagement && !permanent);
    const registered = register.find((l) => l.state === workState);
    const isContract = placement.engagementType != null && placement.engagementType !== 'permanent';

    return (
        <AppShell title={`Placement: ${roleTitle}`} shell={shell}>
            <div className="mx-auto max-w-3xl space-y-6">
                <header className="flex flex-wrap items-end justify-between gap-3">
                    <div>
                        <h1 className="text-2xl font-bold">Placement: {roleTitle}</h1>
                        <p className="text-sm text-stone-500">{candidate ?? 'Candidate'}</p>
                    </div>
                    <ButtonLink href={`/dashboard/requests/${requestId}`} variant="secondary" size="sm">
                        Open role
                    </ButtonLink>
                </header>

                <Card>
                    <CardHeader>
                        <CardTitle>Compliance record</CardTitle>
                    </CardHeader>
                    <CardContent>
                        {canEdit ? (
                            <ActionForm
                                action={`/dashboard/placements/${placement.id}`}
                                method="patch"
                                className="space-y-4"
                            >
                                <div className="grid gap-4 sm:grid-cols-2">
                                    <div className="sm:col-span-2">
                                        <Label htmlFor="engagement_type">Engagement type</Label>
                                        <Select
                                            id="engagement_type"
                                            name="engagement_type"
                                            value={engagement}
                                            onChange={(e) => setEngagement(e.target.value as EngagementType)}
                                            required
                                        >
                                            <option value="" disabled>
                                                Choose…
                                            </option>
                                            {Object.entries(ENGAGEMENT_LABELS).map(([value, label]) => (
                                                <option key={value} value={value}>
                                                    {label}
                                                </option>
                                            ))}
                                        </Select>
                                    </div>
                                    <div>
                                        <Label htmlFor="start_date">Start date</Label>
                                        <Input
                                            id="start_date"
                                            name="start_date"
                                            type="date"
                                            defaultValue={placement.startDate ?? ''}
                                            required
                                        />
                                    </div>
                                    <div>
                                        <Label htmlFor="end_date">End date{permanent ? ' (optional)' : ''}</Label>
                                        <Input
                                            id="end_date"
                                            name="end_date"
                                            type="date"
                                            defaultValue={placement.endDate ?? ''}
                                            required={!permanent}
                                        />
                                    </div>
                                    <div>
                                        <Label htmlFor="work_state">Work location state</Label>
                                        <Select
                                            id="work_state"
                                            name="work_state"
                                            value={workState}
                                            onChange={(e) => setWorkState(e.target.value as AuState)}
                                            required
                                        >
                                            <option value="" disabled>
                                                Choose…
                                            </option>
                                            {schemes.map((s) => (
                                                <option key={s.state} value={s.state}>
                                                    {s.code}
                                                </option>
                                            ))}
                                        </Select>
                                    </div>
                                    <div>
                                        <Label htmlFor="labour_hire_licence">Labour hire licence</Label>
                                        <Input
                                            id="labour_hire_licence"
                                            name="labour_hire_licence"
                                            maxLength={64}
                                            defaultValue={placement.labourHireLicence ?? ''}
                                            placeholder={registered?.licenceNumber ?? ''}
                                            aria-describedby="licence-help"
                                        />
                                        <p id="licence-help" className="mt-1 text-xs text-stone-500">
                                            {needsLicence
                                                ? registered
                                                    ? `Required in ${scheme?.code}. Left blank, the register's licence ${registered.licenceNumber} is used.`
                                                    : `Required in ${scheme?.code}, and the register has no ${scheme?.code} licence.`
                                                : 'Not required for this state and engagement.'}
                                        </p>
                                    </div>
                                    <div>
                                        <Label htmlFor="sjsp_applies">Same Job Same Pay order applies?</Label>
                                        <Select
                                            id="sjsp_applies"
                                            name="sjsp_applies"
                                            defaultValue={placement.sjspApplies}
                                        >
                                            {Object.entries(SJSP_LABELS).map(([value, label]) => (
                                                <option key={value} value={value}>
                                                    {label}
                                                </option>
                                            ))}
                                        </Select>
                                    </div>
                                    <div>
                                        <Label htmlFor="sjsp_order_ref">Order reference (optional)</Label>
                                        <Input
                                            id="sjsp_order_ref"
                                            name="sjsp_order_ref"
                                            maxLength={120}
                                            defaultValue={placement.sjspOrderRef ?? ''}
                                        />
                                    </div>
                                </div>

                                {permanent ? (
                                    <div className="grid gap-4 border-t border-stone-100 pt-4 sm:grid-cols-2">
                                        <div>
                                            <Label htmlFor="salary">Salary (AUD)</Label>
                                            <Input
                                                id="salary"
                                                name="salary"
                                                inputMode="decimal"
                                                defaultValue={centsInput(placement.salaryCents)}
                                                required
                                            />
                                        </div>
                                        <div>
                                            <Label htmlFor="fee_percent">Fee (%)</Label>
                                            <Input
                                                id="fee_percent"
                                                name="fee_percent"
                                                inputMode="decimal"
                                                defaultValue={basisPointsInput(placement.feeBasisPoints)}
                                                required
                                            />
                                        </div>
                                    </div>
                                ) : (
                                    <div className="space-y-3 border-t border-stone-100 pt-4">
                                        <div className="grid gap-4 sm:grid-cols-3">
                                            <div>
                                                <Label htmlFor="rate_unit">Rates are</Label>
                                                <Select
                                                    id="rate_unit"
                                                    name="rate_unit"
                                                    defaultValue={placement.rateUnit ?? 'hour'}
                                                >
                                                    <option value="hour">Per hour</option>
                                                    <option value="day">Per day</option>
                                                </Select>
                                            </div>
                                            <div>
                                                <Label htmlFor="pay_rate">Pay rate (AUD)</Label>
                                                <Input
                                                    id="pay_rate"
                                                    name="pay_rate"
                                                    inputMode="decimal"
                                                    value={pay}
                                                    onChange={(e) => setPay(e.target.value)}
                                                    required
                                                />
                                            </div>
                                            <div>
                                                <Label htmlFor="charge_rate">Charge rate (AUD)</Label>
                                                <Input
                                                    id="charge_rate"
                                                    name="charge_rate"
                                                    inputMode="decimal"
                                                    value={charge}
                                                    onChange={(e) => setCharge(e.target.value)}
                                                    required
                                                />
                                            </div>
                                        </div>
                                        <div aria-live="polite">
                                            <MarginPreview pay={pay} charge={charge} />
                                        </div>
                                    </div>
                                )}

                                <Button type="submit">Save record</Button>
                            </ActionForm>
                        ) : (
                            <dl className="divide-y divide-stone-100">
                                <Field
                                    label="Engagement type"
                                    value={placement.engagementType ? ENGAGEMENT_LABELS[placement.engagementType] : '—'}
                                />
                                <Field
                                    label="Dates"
                                    value={`${formatDate(placement.startDate)} – ${formatDate(placement.endDate)}`}
                                />
                                <Field label="Work state" value={placement.workState?.toUpperCase() ?? '—'} />
                                <Field label="Labour hire licence" value={placement.labourHireLicence ?? '—'} />
                                <Field
                                    label="Same Job Same Pay"
                                    value={`${SJSP_LABELS[placement.sjspApplies]}${placement.sjspOrderRef ? ` (${placement.sjspOrderRef})` : ''}`}
                                />
                                {placement.engagementType === 'permanent' ? (
                                    <>
                                        <Field label="Salary" value={formatCents(placement.salaryCents)} />
                                        <Field
                                            label="Fee"
                                            value={`${formatBasisPoints(placement.feeBasisPoints)} (${formatCents(placement.feeCents)})`}
                                        />
                                    </>
                                ) : (
                                    <>
                                        <Field
                                            label={`Pay rate ${rateUnitLabel(placement.rateUnit)}`}
                                            value={formatCents(placement.payRateCents)}
                                        />
                                        <Field
                                            label={`Charge rate ${rateUnitLabel(placement.rateUnit)}`}
                                            value={formatCents(placement.chargeRateCents)}
                                        />
                                        <Field
                                            label="Margin"
                                            value={
                                                placement.margin
                                                    ? `${formatCents(placement.margin.cents)} · ${formatBasisPoints(placement.margin.basisPoints)}`
                                                    : '—'
                                            }
                                        />
                                    </>
                                )}
                            </dl>
                        )}
                    </CardContent>
                </Card>

                {isContract && (
                    <Card>
                        <CardHeader>
                            <CardTitle>Margin schedule</CardTitle>
                            <p className="mt-1 text-xs text-stone-500">
                                Agreed step-downs. The recruiter gets an email 14 days before each step and on the day.
                                A step not confirmed by the day after becomes overdue.
                            </p>
                        </CardHeader>
                        <CardContent className="space-y-4">
                            <p className="tnum text-sm">
                                Current margin:{' '}
                                <span className="font-semibold">
                                    {placement.margin
                                        ? `${formatCents(placement.margin.cents)} ${rateUnitLabel(placement.rateUnit)} · ${formatBasisPoints(placement.margin.basisPoints)}`
                                        : '—'}
                                </span>
                            </p>
                            {steps.length === 0 ? (
                                <p className="text-sm text-stone-500">No margin changes scheduled.</p>
                            ) : (
                                <ul className="divide-y divide-stone-100">
                                    {steps.map((step) => (
                                        <li
                                            key={step.id}
                                            className="flex flex-wrap items-center justify-between gap-3 py-2 text-sm"
                                        >
                                            <span className="tnum">
                                                From{' '}
                                                <span className="font-semibold">{formatDate(step.effectiveOn)}</span>{' '}
                                                margin drops to{' '}
                                                <span className="font-semibold">
                                                    {formatBasisPoints(step.marginBasisPoints)}
                                                </span>
                                            </span>
                                            <span className="flex items-center gap-2">
                                                <Badge variant={STEP_BADGE[step.status]}>
                                                    {STEP_LABELS[step.status]}
                                                </Badge>
                                                {canEdit && step.status !== 'applied' && (
                                                    <>
                                                        <ActionForm
                                                            action={`/dashboard/margin-steps/${step.id}`}
                                                            method="patch"
                                                        >
                                                            <Button type="submit" variant="secondary" size="sm">
                                                                Confirm applied
                                                            </Button>
                                                        </ActionForm>
                                                        <ActionForm
                                                            action={`/dashboard/margin-steps/${step.id}`}
                                                            method="delete"
                                                            confirm={{
                                                                title: 'Remove this margin step?',
                                                                body: 'Only remove a step that was never agreed. The removal is recorded in the audit trail, and a contractor who can see the summary is told it changed.',
                                                                confirmLabel: 'Remove step',
                                                            }}
                                                        >
                                                            <Button type="submit" variant="ghost" size="sm">
                                                                Remove
                                                            </Button>
                                                        </ActionForm>
                                                    </>
                                                )}
                                            </span>
                                        </li>
                                    ))}
                                </ul>
                            )}
                            {canEdit && (
                                <ActionForm
                                    action={`/dashboard/placements/${placement.id}/margin-steps`}
                                    resetOnSuccess
                                    className="grid gap-3 border-t border-stone-100 pt-4 sm:grid-cols-[180px_140px_auto] sm:items-end"
                                >
                                    <div>
                                        <Label htmlFor="effective_on">From</Label>
                                        <Input id="effective_on" name="effective_on" type="date" min={today} required />
                                    </div>
                                    <div>
                                        <Label htmlFor="margin_percent">New margin (%)</Label>
                                        <Input id="margin_percent" name="margin_percent" inputMode="decimal" required />
                                    </div>
                                    <Button type="submit" variant="secondary">
                                        Schedule step
                                    </Button>
                                </ActionForm>
                            )}
                        </CardContent>
                    </Card>
                )}

                {isContract && (
                    <Card>
                        <CardHeader>
                            <CardTitle>Contractor transparency</CardTitle>
                        </CardHeader>
                        <CardContent className="space-y-3 text-sm">
                            {placement.sharedWithCandidateAt ? (
                                <p>
                                    Shared on {new Date(placement.sharedWithCandidateAt).toLocaleDateString('en-AU')}.
                                    The contractor sees their pay rate, margin, end date and upcoming margin steps on
                                    their Applications page, and gets an email whenever they change.
                                </p>
                            ) : !candidateLinked ? (
                                <p className="text-stone-500">
                                    This candidate applied without a Recruvault account, so there is nowhere to show a
                                    rate summary.
                                </p>
                            ) : (
                                <>
                                    <p className="text-stone-600">
                                        Show the contractor their pay rate, margin, end date and upcoming margin steps.
                                        Once shared, they see every later change and are emailed when it happens.
                                    </p>
                                    {canEdit && (
                                        <ActionForm
                                            action={`/dashboard/placements/${placement.id}/share`}
                                            confirm={{
                                                title: 'Share the rate summary with the contractor?',
                                                body: 'They will see the pay rate, the margin in dollars and per cent, the end date and scheduled margin steps. Sharing cannot be undone.',
                                                confirmLabel: 'Share summary',
                                            }}
                                        >
                                            <Button type="submit" variant="secondary">
                                                Share rate summary with contractor
                                            </Button>
                                        </ActionForm>
                                    )}
                                </>
                            )}
                        </CardContent>
                    </Card>
                )}

                {isContract && canViewTimesheets && (
                    <Card>
                        <CardHeader>
                            <CardTitle>Timesheets</CardTitle>
                        </CardHeader>
                        <CardContent className="flex flex-wrap items-center justify-between gap-3 text-sm">
                            <p className="text-stone-600">
                                {timesheetsEnabled
                                    ? 'Timesheets are on. The client approves each period from an emailed link.'
                                    : candidateLinked
                                      ? 'Timesheets are off. Turn them on to collect hours and get client approval by email.'
                                      : 'This candidate applied without a Recruvault account, so they cannot enter timesheets.'}
                            </p>
                            <ButtonLink href="/dashboard/timesheets" variant="secondary" size="sm">
                                {timesheetsEnabled ? 'View timesheets' : 'Set up timesheets'}
                            </ButtonLink>
                        </CardContent>
                    </Card>
                )}
            </div>
        </AppShell>
    );
}
