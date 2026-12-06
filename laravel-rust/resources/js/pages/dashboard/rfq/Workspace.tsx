import { Link } from '@inertiajs/react';
import { BookOpen, ShieldCheck } from 'lucide-react';
import { useState } from 'react';

import { ActionForm } from '@/components/action-form';
import { AppShell, type Shell } from '@/components/app-shell';
import { centsInput, countWords, formatCents, RfqCountdownBadge, SlotsUsed, type Rfq } from '@/components/rfq';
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
    statusBadgeVariant,
} from '@/components/ui';
import { applicationStatusLabel } from '@/lib/application-status';

interface Suggestion {
    source: 'candidate' | 'library';
    title: string;
    prompt?: string;
    tags?: string[];
    body: string;
}

interface Response {
    id: string;
    body: string;
    wordCount: number;
    authorship: 'human' | 'ai_assisted';
    state: 'draft' | 'final';
    signedOffName: string | null;
    signedOffAt: string | null;
}

interface Criterion {
    id: string;
    text: string;
    wordLimit: number | null;
    response: Response | null;
    suggestions: Suggestion[];
}

interface Pricing {
    payRateCents: number;
    rateUnit: 'hour' | 'day';
    marginKind: 'percent' | 'amount';
    marginValue: number;
    marginCents: number;
    chargeRateCents: number;
    gstNote: string | null;
    engagementEnd: string | null;
    sharedWithCandidateAt: string | null;
}

interface Props {
    shell: Shell;
    submission: { id: string; requestId: string; status: string; responderEmail: string | null; purged: boolean };
    roleTitle: string;
    rfq: Rfq;
    criteria: Criterion[];
    pricing: Pricing | null;
    signerName: string;
    canEdit: boolean;
}

function CriterionEditor({
    submissionId,
    criterion,
    index,
    signerName,
    canEdit,
}: {
    submissionId: string;
    criterion: Criterion;
    index: number;
    signerName: string;
    canEdit: boolean;
}) {
    const response = criterion.response;
    const [body, setBody] = useState(response?.body ?? '');
    const words = countWords(body);
    const limit = criterion.wordLimit;
    const over = limit !== null && words > limit;
    const changed = body.trim() !== (response?.body ?? '').trim();
    const countId = `count-${criterion.id}`;
    const action = `/dashboard/submissions/${submissionId}/rfq/criteria/${criterion.id}`;

    return (
        <Card>
            <CardHeader className="space-y-2">
                <div className="flex flex-wrap items-start justify-between gap-2">
                    <CardTitle>
                        {index + 1}. {criterion.text}
                    </CardTitle>
                    {response?.state === 'final' ? (
                        <Badge variant="green">
                            <ShieldCheck className="h-3.5 w-3.5" aria-hidden />
                            Final, signed off by {response.signedOffName}
                        </Badge>
                    ) : (
                        <Badge variant="amber">{response ? 'Draft' : 'Not started'}</Badge>
                    )}
                </div>
            </CardHeader>
            <CardContent className="space-y-3">
                {canEdit ? (
                    <ActionForm action={action} method="put" className="space-y-2">
                        <Label htmlFor={`body-${criterion.id}`}>Response</Label>
                        <Textarea
                            id={`body-${criterion.id}`}
                            name="body"
                            rows={8}
                            value={body}
                            onChange={(e) => setBody(e.target.value)}
                            aria-describedby={countId}
                            aria-invalid={over || undefined}
                        />
                        <p
                            id={countId}
                            aria-live="polite"
                            className={`tnum text-xs ${over ? 'font-semibold text-red-700' : 'text-stone-500'}`}
                        >
                            {limit !== null ? `${words} of ${limit} words` : `${words} words`}
                            {over && ` (${words - limit} over the limit)`}
                        </p>
                        <div className="flex flex-wrap items-end gap-3">
                            <div>
                                <Label htmlFor={`authorship-${criterion.id}`}>Authorship</Label>
                                <Select
                                    id={`authorship-${criterion.id}`}
                                    name="authorship"
                                    defaultValue={response?.authorship ?? 'human'}
                                >
                                    <option value="human">Human-written</option>
                                    <option value="ai_assisted">AI-assisted</option>
                                </Select>
                            </div>
                            <Button type="submit" variant="secondary">
                                Save draft
                            </Button>
                        </div>
                        {response?.state === 'final' && changed && (
                            <p className="text-xs text-amber-800">
                                Saving changes returns this response to draft. It will need a new sign-off.
                            </p>
                        )}
                    </ActionForm>
                ) : (
                    <p className="whitespace-pre-wrap text-sm">{response?.body ?? 'No response yet.'}</p>
                )}

                {canEdit && response && response.state === 'draft' && !changed && (
                    <ActionForm
                        action={`${action}/sign-off`}
                        className="space-y-2 rounded-md border border-stone-200 bg-stone-50 p-3"
                    >
                        <p className="text-xs text-stone-600">
                            The APSC discounts long AI-written pitches. A named person must read and approve each
                            response before it goes into the pack. Your sign-off is recorded in the audit trail.
                        </p>
                        <div className="flex flex-wrap items-end gap-3">
                            <div>
                                <Label htmlFor={`signer-${criterion.id}`}>Your full name</Label>
                                <Input
                                    id={`signer-${criterion.id}`}
                                    name="signer_name"
                                    defaultValue={signerName}
                                    required
                                />
                            </div>
                            <label className="flex items-center gap-2 text-sm">
                                <input type="checkbox" name="confirm" value="yes" required />I have read this response
                                and approve it
                            </label>
                            <Button type="submit" disabled={over}>
                                Sign off as final
                            </Button>
                        </div>
                    </ActionForm>
                )}

                {canEdit && criterion.suggestions.length > 0 && (
                    <details className="rounded-md border border-stone-200">
                        <summary className="cursor-pointer px-3 py-2 text-sm font-medium">
                            <BookOpen className="mr-1 inline h-4 w-4" aria-hidden />
                            {criterion.suggestions.length} earlier answer
                            {criterion.suggestions.length === 1 ? '' : 's'} to draw on
                        </summary>
                        <ul className="divide-y divide-stone-100 border-t border-stone-100">
                            {criterion.suggestions.map((s, i) => (
                                <li key={i} className="space-y-1 p-3 text-sm">
                                    <div className="flex flex-wrap items-center gap-2">
                                        <Badge variant={s.source === 'candidate' ? 'blue' : 'default'}>
                                            {s.source === 'candidate' ? 'This candidate' : 'Answer library'}
                                        </Badge>
                                        <span className="font-medium">{s.title}</span>
                                    </div>
                                    {s.prompt && <p className="text-xs text-stone-500">Answered: {s.prompt}</p>}
                                    <p className="whitespace-pre-wrap text-stone-700">{s.body}</p>
                                </li>
                            ))}
                        </ul>
                        <p className="border-t border-stone-100 px-3 py-2 text-xs text-stone-500">
                            Suggestions only. Copy and adapt what fits; nothing is filled in for you.
                        </p>
                    </details>
                )}
            </CardContent>
        </Card>
    );
}

function PricingCard({
    submissionId,
    pricing,
    canEdit,
}: {
    submissionId: string;
    pricing: Pricing | null;
    canEdit: boolean;
}) {
    const base = `/dashboard/submissions/${submissionId}/rfq/pricing`;
    const margin =
        pricing?.marginKind === 'percent' ? (pricing.marginValue / 100).toFixed(2) : centsInput(pricing?.marginValue);
    return (
        <Card>
            <CardHeader className="flex flex-wrap items-center justify-between gap-2">
                <CardTitle>Pricing pack</CardTitle>
                {pricing?.sharedWithCandidateAt ? (
                    <Badge variant="green">Shared with candidate</Badge>
                ) : (
                    <Badge>Not shared with candidate</Badge>
                )}
            </CardHeader>
            <CardContent className="space-y-4">
                {pricing && (
                    <dl className="tnum grid gap-x-6 gap-y-1 text-sm sm:grid-cols-2">
                        <div className="flex justify-between gap-2">
                            <dt className="text-stone-500">Candidate pay rate</dt>
                            <dd>
                                {formatCents(pricing.payRateCents)} per {pricing.rateUnit}
                            </dd>
                        </div>
                        <div className="flex justify-between gap-2">
                            <dt className="text-stone-500">Margin</dt>
                            <dd>
                                {formatCents(pricing.marginCents)}
                                {pricing.marginKind === 'percent' && ` (${(pricing.marginValue / 100).toFixed(2)}%)`}
                            </dd>
                        </div>
                        <div className="flex justify-between gap-2">
                            <dt className="font-medium text-stone-700">Charge rate</dt>
                            <dd className="font-semibold">
                                {formatCents(pricing.chargeRateCents)} per {pricing.rateUnit}
                            </dd>
                        </div>
                        <div className="flex justify-between gap-2">
                            <dt className="text-stone-500">Engagement ends</dt>
                            <dd>
                                {pricing.engagementEnd
                                    ? new Date(`${pricing.engagementEnd}T00:00:00`).toLocaleDateString('en-AU')
                                    : 'Not set'}
                            </dd>
                        </div>
                        <div className="sm:col-span-2 text-xs text-stone-500">
                            {pricing.gstNote ?? 'Rates exclude GST.'}
                        </div>
                    </dl>
                )}
                {canEdit && (
                    <ActionForm action={base} method="put" className="space-y-3">
                        <div className="grid gap-3 sm:grid-cols-3">
                            <div>
                                <Label htmlFor="payRate">Pay rate ($)</Label>
                                <Input
                                    id="payRate"
                                    name="pay_rate"
                                    inputMode="decimal"
                                    defaultValue={centsInput(pricing?.payRateCents)}
                                    required
                                />
                            </div>
                            <div>
                                <Label htmlFor="rateUnit">Per</Label>
                                <Select id="rateUnit" name="rate_unit" defaultValue={pricing?.rateUnit ?? 'hour'}>
                                    <option value="hour">Hour</option>
                                    <option value="day">Day</option>
                                </Select>
                            </div>
                            <div>
                                <Label htmlFor="engagementEnd">Engagement end date</Label>
                                <Input
                                    id="engagementEnd"
                                    name="engagement_end"
                                    type="date"
                                    defaultValue={pricing?.engagementEnd ?? ''}
                                />
                            </div>
                            <div>
                                <Label htmlFor="marginKind">Margin type</Label>
                                <Select
                                    id="marginKind"
                                    name="margin_kind"
                                    defaultValue={pricing?.marginKind ?? 'percent'}
                                >
                                    <option value="percent">Percentage of pay rate</option>
                                    <option value="amount">Dollar amount</option>
                                </Select>
                            </div>
                            <div>
                                <Label htmlFor="marginValue">Margin (% or $)</Label>
                                <Input
                                    id="marginValue"
                                    name="margin_value"
                                    inputMode="decimal"
                                    defaultValue={margin}
                                    required
                                />
                            </div>
                            <div>
                                <Label htmlFor="gstNote">GST note</Label>
                                <Input
                                    id="gstNote"
                                    name="gst_note"
                                    defaultValue={pricing?.gstNote ?? 'Rates exclude GST.'}
                                />
                            </div>
                        </div>
                        <p className="text-xs text-stone-500">
                            The charge rate is worked out from the pay rate and margin when you save.
                        </p>
                        <Button type="submit" variant="secondary">
                            Save pricing
                        </Button>
                    </ActionForm>
                )}
                {canEdit && pricing && (
                    <ActionForm
                        action={`${base}/share`}
                        method={pricing.sharedWithCandidateAt ? 'delete' : 'post'}
                        className="flex flex-wrap items-center gap-3 border-t border-stone-100 pt-3"
                    >
                        <p className="max-w-lg text-xs text-stone-600">
                            DMP2 requires you to tell the worker their agreed rate, your margin, and the engagement end
                            date. Sharing shows these on the candidate&apos;s application view.
                        </p>
                        <Button type="submit" variant={pricing.sharedWithCandidateAt ? 'ghost' : 'default'}>
                            {pricing.sharedWithCandidateAt ? 'Stop sharing' : 'Share with candidate'}
                        </Button>
                    </ActionForm>
                )}
            </CardContent>
        </Card>
    );
}

export default function RfqWorkspace({
    shell,
    submission,
    roleTitle,
    rfq,
    criteria,
    pricing,
    signerName,
    canEdit,
}: Props) {
    const final = criteria.filter((c) => c.response?.state === 'final').length;
    return (
        <AppShell title={`RFQ response: ${roleTitle}`} shell={shell}>
            <div className="mx-auto max-w-3xl space-y-6">
                <div className="space-y-2">
                    <Link
                        href={`/dashboard/requests/${submission.requestId}`}
                        className="text-sm text-stone-500 hover:text-accent"
                    >
                        Back to {roleTitle}
                    </Link>
                    <div className="flex flex-wrap items-center justify-between gap-2">
                        <div>
                            <h1 className="text-2xl font-bold">RFQ response</h1>
                            <p className="text-sm text-stone-500">
                                {submission.responderEmail ?? 'Candidate'} · {final} of {criteria.length} criteria final
                            </p>
                        </div>
                        <Badge variant={statusBadgeVariant(submission.status)}>
                            {applicationStatusLabel(submission.status)}
                        </Badge>
                    </div>
                    <div className="flex flex-wrap gap-2">
                        {rfq.countdown && <RfqCountdownBadge countdown={rfq.countdown} />}
                        <SlotsUsed used={rfq.slotsUsed} max={rfq.maxCandidates} />
                    </div>
                    <p className="text-xs text-stone-500">
                        Responses are entered by the recruiter. Moving this candidate to Shortlisted or later uses one
                        of the RFQ&apos;s slots.
                    </p>
                </div>

                {submission.purged ? (
                    <Card>
                        <CardContent className="py-10 text-center text-stone-500">
                            This application&apos;s data has been deleted.
                        </CardContent>
                    </Card>
                ) : (
                    <>
                        {criteria.length === 0 && (
                            <Card>
                                <CardContent className="text-sm text-stone-500">
                                    Add selection criteria on the role page to start drafting responses.
                                </CardContent>
                            </Card>
                        )}
                        {criteria.map((criterion, index) => (
                            <CriterionEditor
                                key={criterion.id}
                                submissionId={submission.id}
                                criterion={criterion}
                                index={index}
                                signerName={signerName}
                                canEdit={canEdit}
                            />
                        ))}
                        <PricingCard submissionId={submission.id} pricing={pricing} canEdit={canEdit} />
                    </>
                )}
            </div>
        </AppShell>
    );
}
