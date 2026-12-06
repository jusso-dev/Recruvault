import { ActionForm } from '@/components/action-form';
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
    Textarea,
} from '@/components/ui';

export type ClearanceStatus = 'active' | 'inactive' | 'expired';

export interface ClearanceRecord {
    level: string | null;
    levelLabel: string | null;
    status: ClearanceStatus;
    sponsorType: 'commonwealth' | 'disp' | 'unknown';
    sponsorName: string | null;
    grantedOn: string | null;
    lastRevalidatedOn: string | null;
    nextRevalidationOn: string | null;
    computedNextRevalidationOn: string | null;
    csid: string | null;
    changingEmployer: boolean;
    remindersEnabled: boolean;
    guidance: {
        lapseWarning: {
            nextRevalidationOn: string;
            daysLeft: number;
            feeCents: number | null;
            medianBusinessDays: number | null;
        } | null;
        lapsed: boolean;
        showHandover: boolean;
        pvTransition: boolean;
    };
}

export interface Sponsorability {
    required: string;
    sponsor: string;
    sponsorable: boolean;
    summary: string;
    securityOfficerNote: string | null;
    feeCents: number | null;
    medianBusinessDays: number | null;
    estimatedClearBy: string | null;
}

export interface ClearanceRequirement {
    required: string | null;
    requiredLabel: string | null;
    sponsor: string;
    sponsorability: Sponsorability | null;
}

export interface SubmissionClearance {
    level: string | null;
    levelLabel: string | null;
    status: ClearanceStatus | null;
    nextRevalidationOn: string | null;
    required: string | null;
    assessment: 'meets' | 'below' | 'inactive' | 'expired' | 'not_declared' | null;
    attestation: {
        orgName: string;
        confirmedOn: string;
        officerName: string;
        note: string | null;
        recordedBy: string;
        recordedAt: string;
    } | null;
}

export const CLEARANCE_LEVELS = [
    { value: 'baseline', label: 'Baseline' },
    { value: 'nv1', label: 'NV1' },
    { value: 'nv2', label: 'NV2' },
    { value: 'pv', label: 'PV (being replaced by TS-PA)' },
    { value: 'tspa', label: 'TS-PA' },
];

const STATUS_LABELS: Record<ClearanceStatus, string> = {
    active: 'Active (sponsored)',
    inactive: 'Inactive (no sponsor)',
    expired: 'Expired',
};

const ASSESSMENT: Record<string, { label: string; variant: 'green' | 'amber' | 'red' | 'default' }> = {
    meets: { label: 'Meets requirement', variant: 'green' },
    below: { label: 'Below requirement', variant: 'red' },
    inactive: { label: 'Level meets, but inactive', variant: 'amber' },
    expired: { label: 'Expired', variant: 'red' },
    not_declared: { label: 'Not declared', variant: 'default' },
};

function date(value: string | null | undefined): string {
    return value ? new Date(`${value}T00:00:00`).toLocaleDateString('en-AU', { dateStyle: 'medium' }) : '';
}

function dollars(cents: number): string {
    return (cents / 100).toLocaleString('en-AU', { style: 'currency', currency: 'AUD' });
}

function SelfDeclared() {
    return <Badge>Self-declared</Badge>;
}

/** The candidate's clearance record: the form and its lifecycle guidance. */
export function ClearanceRecordCard({ record }: { record: ClearanceRecord | null }) {
    const guidance = record?.guidance;

    return (
        <Card>
            <CardHeader>
                <div className="flex items-center justify-between gap-3">
                    <CardTitle>Security clearance</CardTitle>
                    <SelfDeclared />
                </div>
            </CardHeader>
            <CardContent className="space-y-4">
                <p className="max-w-3xl text-sm leading-6 text-stone-600">
                    Keep your AGSVA clearance details current so you know before it lapses. Everything here is
                    self-declared: there is no public way to verify a clearance, and Recruvault does not check it with
                    AGSVA. Sponsor name, dates and your CSID are encrypted with your key.
                </p>

                {guidance?.lapsed && (
                    <p role="alert" className="rounded-lg border border-red-200 bg-red-50 p-3 text-sm text-red-900">
                        The revalidation date on this record has passed while the clearance was inactive, so it has most
                        likely expired. Update the status to expired, or check with AGSVA through a sponsor.
                    </p>
                )}

                {guidance?.lapseWarning && (
                    <div
                        role="alert"
                        className="space-y-1 rounded-lg border border-amber-200 bg-amber-50 p-3 text-sm text-amber-900"
                    >
                        <p className="font-medium">
                            Your inactive clearance lapses on {date(guidance.lapseWarning.nextRevalidationOn)} (
                            {guidance.lapseWarning.daysLeft} days).
                        </p>
                        <p>
                            At its revalidation date an inactive clearance becomes expired. After that you need a full
                            new application
                            {guidance.lapseWarning.feeCents !== null &&
                            guidance.lapseWarning.medianBusinessDays !== null
                                ? `, which costs ${dollars(guidance.lapseWarning.feeCents)} (ex GST) in AGSVA fees and takes about ${guidance.lapseWarning.medianBusinessDays} business days at the current median.`
                                : '. Fees from 1 July 2026 are $810.91 (Baseline), $1,724.55 (NV1) or $3,445.45 (NV2), ex GST, and median processing is about 21, 70 or 104 business days.'}{' '}
                            A DISP member or Commonwealth agency can reactivate it quickly before then.
                        </p>
                    </div>
                )}

                {guidance?.pvTransition && (
                    <p className="rounded-lg border border-sky-200 bg-sky-50 p-3 text-sm text-sky-900">
                        TS-PA replaced Positive Vetting (PV) from 20 November 2025. PV holders move across to TS-PA at
                        their next revalidation. Update your level once that happens.
                    </p>
                )}

                {guidance?.showHandover && (
                    <div className="rounded-lg border border-stone-200 bg-stone-50 p-3 text-sm text-stone-700">
                        <p className="font-medium text-stone-900">Sponsor handover checklist</p>
                        <ol className="mt-2 list-decimal space-y-1 pl-5">
                            <li>
                                Confirm the new employer is a Commonwealth agency or a DISP member at a high enough
                                level.
                            </li>
                            <li>
                                Ask the new sponsor to register its interest in your clearance with AGSVA{' '}
                                <strong>before</strong> your current sponsor withdraws.
                            </li>
                            <li>Only then let your current sponsor withdraw its interest.</li>
                            <li>
                                If there is a gap, your clearance drops to inactive and lapses at its revalidation date.
                                Record the change here so reminders start.
                            </li>
                        </ol>
                    </div>
                )}

                <ActionForm action="/wallet/clearance" method="put" className="space-y-3">
                    <div className="grid grid-cols-1 gap-3 sm:grid-cols-3">
                        <div>
                            <Label htmlFor="c_level">Level</Label>
                            <Select id="c_level" name="level" defaultValue={record?.level ?? 'baseline'} required>
                                {CLEARANCE_LEVELS.map((l) => (
                                    <option key={l.value} value={l.value}>
                                        {l.label}
                                    </option>
                                ))}
                            </Select>
                        </div>
                        <div>
                            <Label htmlFor="c_status">Status</Label>
                            <Select id="c_status" name="status" defaultValue={record?.status ?? 'active'} required>
                                {Object.entries(STATUS_LABELS).map(([value, label]) => (
                                    <option key={value} value={value}>
                                        {label}
                                    </option>
                                ))}
                            </Select>
                        </div>
                        <div>
                            <Label htmlFor="c_sponsor_type">Sponsor type</Label>
                            <Select
                                id="c_sponsor_type"
                                name="sponsor_type"
                                defaultValue={record?.sponsorType ?? 'unknown'}
                                required
                            >
                                <option value="commonwealth">Commonwealth agency</option>
                                <option value="disp">DISP member</option>
                                <option value="unknown">Unknown</option>
                            </Select>
                        </div>
                        <div>
                            <Label htmlFor="c_sponsor_name">Sponsor name (optional)</Label>
                            <Input id="c_sponsor_name" name="sponsor_name" defaultValue={record?.sponsorName ?? ''} />
                        </div>
                        <div>
                            <Label htmlFor="c_granted">Grant date</Label>
                            <Input
                                id="c_granted"
                                name="granted_on"
                                type="date"
                                defaultValue={record?.grantedOn ?? ''}
                            />
                        </div>
                        <div>
                            <Label htmlFor="c_last">Last revalidation</Label>
                            <Input
                                id="c_last"
                                name="last_revalidated_on"
                                type="date"
                                defaultValue={record?.lastRevalidatedOn ?? ''}
                            />
                        </div>
                        <div>
                            <Label htmlFor="c_next">Next revalidation</Label>
                            <Input
                                id="c_next"
                                name="next_revalidation_on"
                                type="date"
                                defaultValue={record?.nextRevalidationOn ?? ''}
                                aria-describedby="c_next_help"
                            />
                            <p id="c_next_help" className="mt-1 text-xs text-stone-500">
                                Leave blank to work it out from the cycle (Baseline 15 years, NV1 10, NV2 and PV/TS-PA
                                7).
                                {record?.computedNextRevalidationOn &&
                                    ` Calculated: ${date(record.computedNextRevalidationOn)}.`}
                            </p>
                        </div>
                        <div>
                            <Label htmlFor="c_csid">CSID (optional)</Label>
                            <Input id="c_csid" name="csid" defaultValue={record?.csid ?? ''} autoComplete="off" />
                        </div>
                    </div>
                    <div className="flex flex-col gap-2 text-sm">
                        <label className="flex items-center gap-2">
                            <input
                                type="checkbox"
                                name="changing_employer"
                                defaultChecked={record?.changingEmployer ?? false}
                            />
                            I&apos;m changing employer
                        </label>
                        <label className="flex items-center gap-2">
                            <input
                                type="checkbox"
                                name="reminders_enabled"
                                defaultChecked={record?.remindersEnabled ?? true}
                            />
                            Email me 12, 6, 3 and 1 month before revalidation while my clearance is inactive
                        </label>
                    </div>
                    <div className="flex flex-wrap gap-2">
                        <Button type="submit">Save clearance record</Button>
                    </div>
                </ActionForm>
                {record && (
                    <ActionForm
                        action="/wallet/clearance"
                        method="delete"
                        confirm={{
                            title: 'Remove clearance record?',
                            body: 'The lifecycle details are crypto-shredded and reminders stop. Your clearance level and CSID stay in your credentials until you delete them.',
                            confirmLabel: 'Remove record',
                        }}
                    >
                        <Button type="submit" variant="ghost" size="sm">
                            Remove record
                        </Button>
                    </ActionForm>
                )}
            </CardContent>
        </Card>
    );
}

/** A role's clearance requirement, sponsorability, and the form to change them. */
export function ClearanceRequirementCard({
    roleId,
    clearance,
    canEdit,
}: {
    roleId: string;
    clearance: ClearanceRequirement;
    canEdit: boolean;
}) {
    const s = clearance.sponsorability;

    return (
        <Card>
            <CardHeader>
                <CardTitle>Clearance requirement</CardTitle>
            </CardHeader>
            <CardContent className="space-y-3 text-sm">
                {clearance.required ? (
                    <div className="space-y-2">
                        <p>
                            Requires <strong>{clearance.requiredLabel}</strong>.
                        </p>
                        {s && (
                            <div className="space-y-1">
                                <Badge variant={s.sponsorable ? 'green' : 'amber'}>
                                    {s.sponsorable ? 'Sponsorable' : 'Not sponsorable'}
                                </Badge>
                                <p className="text-stone-600">{s.summary}</p>
                                {s.securityOfficerNote && <p className="text-stone-600">{s.securityOfficerNote}</p>}
                                {s.sponsorable && s.medianBusinessDays !== null && s.estimatedClearBy && (
                                    <p className="text-stone-600">
                                        For candidates without it: about {s.medianBusinessDays} business days at the
                                        AGSVA median, so roughly {date(s.estimatedClearBy)} if lodged today
                                        {s.feeCents !== null && `, with ${dollars(s.feeCents)} (ex GST) in fees`}.
                                        Medians move; treat this as an estimate.
                                    </p>
                                )}
                            </div>
                        )}
                    </div>
                ) : (
                    <p className="text-stone-500">No clearance requirement set.</p>
                )}

                {canEdit && (
                    <ActionForm
                        action={`/dashboard/requests/${roleId}/clearance`}
                        method="put"
                        className="grid items-end gap-3 border-t border-stone-100 pt-3 sm:grid-cols-[1fr_1fr_auto]"
                    >
                        <div>
                            <Label htmlFor="r_clearance">Required level</Label>
                            <Select
                                id="r_clearance"
                                name="clearance_required"
                                defaultValue={clearance.required ?? 'none'}
                            >
                                <option value="none">None</option>
                                {CLEARANCE_LEVELS.map((l) => (
                                    <option key={l.value} value={l.value}>
                                        {l.label}
                                    </option>
                                ))}
                            </Select>
                        </div>
                        <div>
                            <Label htmlFor="r_sponsor">Employer can sponsor</Label>
                            <Select id="r_sponsor" name="clearance_sponsor" defaultValue={clearance.sponsor}>
                                <option value="none">No</option>
                                <option value="disp_1">Yes, DISP Level 1</option>
                                <option value="disp_2">Yes, DISP Level 2</option>
                                <option value="disp_3">Yes, DISP Level 3</option>
                                <option value="commonwealth">Yes, Commonwealth agency</option>
                            </Select>
                        </div>
                        <Button type="submit" variant="secondary">
                            Save
                        </Button>
                    </ActionForm>
                )}
            </CardContent>
        </Card>
    );
}

/** The declared clearance on a submission against the role, and the optional attestation. */
export function SubmissionClearanceCard({
    submissionId,
    clearance,
    canAttest,
}: {
    submissionId: string;
    clearance: SubmissionClearance;
    canAttest: boolean;
}) {
    if (!clearance.level && !clearance.required && !clearance.attestation) {
        return null;
    }
    const assessment = clearance.assessment ? ASSESSMENT[clearance.assessment] : null;
    const attestation = clearance.attestation;

    return (
        <Card>
            <CardHeader>
                <div className="flex items-center justify-between gap-3">
                    <CardTitle>Clearance</CardTitle>
                    <SelfDeclared />
                </div>
            </CardHeader>
            <CardContent className="space-y-3 text-sm">
                <dl className="divide-y divide-stone-100">
                    <div className="flex justify-between gap-4 py-2">
                        <dt className="text-stone-600">Declared level</dt>
                        <dd className="font-medium">{clearance.levelLabel ?? 'Not declared'}</dd>
                    </div>
                    <div className="flex justify-between gap-4 py-2">
                        <dt className="text-stone-600">Declared status</dt>
                        <dd className="font-medium">
                            {clearance.status ? STATUS_LABELS[clearance.status] : 'Not shared'}
                        </dd>
                    </div>
                    {clearance.nextRevalidationOn && (
                        <div className="flex justify-between gap-4 py-2">
                            <dt className="text-stone-600">Next revalidation</dt>
                            <dd className="font-medium">{date(clearance.nextRevalidationOn)}</dd>
                        </div>
                    )}
                    {assessment && (
                        <div className="flex justify-between gap-4 py-2">
                            <dt className="text-stone-600">Against the role</dt>
                            <dd>
                                <Badge variant={assessment.variant}>{assessment.label}</Badge>
                            </dd>
                        </div>
                    )}
                </dl>

                {attestation ? (
                    <div className="rounded-lg border border-emerald-200 bg-emerald-50 p-3 text-emerald-900">
                        <p className="font-medium">
                            Attested by {attestation.orgName} on {date(attestation.confirmedOn)}
                        </p>
                        <p>
                            Confirmed with the sponsor&apos;s Security Officer, {attestation.officerName}. Recorded by{' '}
                            {attestation.recordedBy}.
                        </p>
                        {attestation.note && <p className="mt-1 text-emerald-800">{attestation.note}</p>}
                    </div>
                ) : null}
                <p className="text-xs text-stone-500">
                    Clearance values are declared by the candidate. An attestation records your organisation&apos;s own
                    check with the sponsor&apos;s Security Officer; it is not an AGSVA verification.
                </p>

                {canAttest && (
                    <ActionForm
                        action={`/dashboard/submissions/${submissionId}/clearance-attestation`}
                        className="space-y-3 border-t border-stone-100 pt-3"
                    >
                        <p className="font-medium">
                            {attestation ? 'Replace attestation' : 'Record a Security Officer confirmation'}
                        </p>
                        <div className="grid gap-3 sm:grid-cols-2">
                            <div>
                                <Label htmlFor="a_officer">Security Officer name</Label>
                                <Input id="a_officer" name="officer_name" required maxLength={120} />
                            </div>
                            <div>
                                <Label htmlFor="a_date">Date confirmed</Label>
                                <Input id="a_date" name="confirmed_on" type="date" required />
                            </div>
                        </div>
                        <div>
                            <Label htmlFor="a_note">Note (optional)</Label>
                            <Textarea id="a_note" name="note" rows={2} maxLength={500} />
                        </div>
                        <Button type="submit" variant="secondary">
                            Confirmed with sponsor&apos;s Security Officer
                        </Button>
                    </ActionForm>
                )}
            </CardContent>
        </Card>
    );
}
