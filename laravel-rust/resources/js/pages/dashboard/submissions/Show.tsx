import { ActionForm } from '@/components/action-form';
import { AppShell, type Shell } from '@/components/app-shell';
import { ReferenceChecksCard, type ReferenceChecks } from '@/components/reference-checks';
import { waitingOn, type WaitingReviewer } from '@/components/courtesy';
import { DuplicateBadge, RepresentationBadge, type RepresentationStatus } from '@/components/representation';
import { SubmissionClearanceCard, type SubmissionClearance } from '@/components/clearance';
import {
    Badge,
    Button,
    ButtonLink,
    Card,
    CardContent,
    CardHeader,
    CardTitle,
    Label,
    Select,
    statusBadgeVariant,
    Textarea,
} from '@/components/ui';
import { applicationStatusLabel } from '@/lib/application-status';
import { SignalsPanel, TriageCriteria, type Signal, type Triage } from '@/components/triage';

interface Props {
    shell: Shell;
    submission: {
        id: string;
        requestId: string;
        status: string;
        responderEmail: string | null;
        submittedAt: string | null;
        purgedAt: string | null;
    };
    roleTitle: string;
    values: { fieldId: string; label: string; sensitive: boolean; value: string | null }[];
    documents: { fieldId: string; label: string; documentId: string; fileName: string; scanStatus: string }[];
    reviewers: { userId: string; name: string; email: string }[];
    shares: { userId: string; name: string; email: string; createdAt: string }[];
    canSetStatus: boolean;
    canDelete: boolean;
    representation: RepresentationStatus;
    clearance: SubmissionClearance;
    canAttest: boolean;
    placementId: string | null;
    signals: Signal[];
    triage: Triage | null;
    canReviewSignals: boolean;
    feedback: {
        userId: string;
        reviewerName: string;
        recommendation: 'recommend' | 'do_not_recommend';
        note: string | null;
        updatedAt: string;
    }[];
    canGiveFeedback: boolean;
    myNote: string | null;
    courtesyLog: {
        kind: 'in_progress' | 'not_progressing' | 'reviewer_nudge';
        status: 'scheduled' | 'sent' | 'suppressed' | 'cancelled';
        reviewerName: string | null;
        sendAfter: string;
        sentAt: string | null;
    }[];
    waitingOnReviewers: WaitingReviewer[];
    references: ReferenceChecks;
    canRequestReferences: boolean;
}

const COURTESY_KIND: Record<string, string> = {
    in_progress: '“Still in progress” update to the candidate',
    not_progressing: '“Not progressing” message to the candidate',
    reviewer_nudge: 'Reminder to',
};

function courtesyStatus(entry: Props['courtesyLog'][number]) {
    const date = (at: string) =>
        new Date(at).toLocaleString('en-AU', { day: 'numeric', month: 'short', hour: 'numeric', minute: '2-digit' });
    switch (entry.status) {
        case 'sent':
            return `Sent ${date(entry.sentAt ?? entry.sendAfter)}`;
        case 'scheduled':
            return `Sends ${date(entry.sendAfter)}`;
        case 'suppressed':
            return 'Not sent: the address has bounced or complained';
        default:
            return 'Cancelled';
    }
}

export default function ShowSubmission({
    shell,
    submission,
    roleTitle,
    values,
    documents,
    reviewers,
    shares,
    canSetStatus,
    canDelete,
    representation,
    clearance,
    canAttest,
    placementId,
    signals,
    triage,
    canReviewSignals,
    feedback,
    canGiveFeedback,
    myNote,
    courtesyLog,
    waitingOnReviewers,
    references,
    canRequestReferences,
}: Props) {
    const held = courtesyLog.some((entry) => entry.kind === 'not_progressing' && entry.status === 'scheduled');
    return (
        <AppShell title={`Submission: ${roleTitle}`} shell={shell}>
            <div className="mx-auto max-w-3xl space-y-6">
                <div className="flex items-center justify-between">
                    <div>
                        <h1 className="text-2xl font-bold">Submission: {roleTitle}</h1>
                        <p className="text-sm text-stone-500">
                            {submission.responderEmail ?? 'responder'} ·{' '}
                            {submission.submittedAt ? new Date(submission.submittedAt).toLocaleString('en-AU') : ''}
                        </p>
                    </div>
                    <Badge variant={statusBadgeVariant(submission.status)}>
                        {applicationStatusLabel(submission.status)}
                    </Badge>
                </div>

                <Card>
                    <CardHeader>
                        <CardTitle>Right to represent</CardTitle>
                    </CardHeader>
                    <CardContent className="space-y-2 text-sm">
                        <div className="flex flex-wrap items-center gap-2">
                            <RepresentationBadge status={representation.status} />
                            {representation.duplicate && <DuplicateBadge />}
                            {representation.opportunityRef && (
                                <span className="font-mono text-xs text-stone-600">
                                    {representation.opportunityRef}
                                </span>
                            )}
                        </div>
                        {representation.grantedAt && (
                            <p className="tnum text-xs text-stone-500">
                                Given {new Date(representation.grantedAt).toLocaleDateString('en-AU')}
                                {representation.expiresAt &&
                                    ` · ends ${new Date(representation.expiresAt).toLocaleDateString('en-AU')}`}
                            </p>
                        )}
                        {representation.required && representation.status !== 'active' && (
                            <p className="text-stone-700">
                                You can&apos;t move this candidate to shortlist or later until they give you the right
                                to represent them. Send them a new secure link to ask.
                            </p>
                        )}
                        {representation.duplicate && (
                            <p
                                role="status"
                                className="rounded-lg border border-amber-200 bg-amber-50 p-3 text-amber-900"
                            >
                                Another representation exists for this opportunity. Buyers usually withdraw every
                                submission when two agencies put forward the same candidate. Check with the candidate
                                before you submit.
                            </p>
                        )}
                        {!representation.required && representation.status === 'missing' && (
                            <p className="text-xs text-stone-500">
                                This role doesn&apos;t require representation consent.
                            </p>
                        )}
                    </CardContent>
                </Card>
                {placementId && (
                    <Card>
                        <CardContent className="flex flex-wrap items-center justify-between gap-3 py-4 text-sm">
                            <span>This application is placed. Record the engagement, licence and rates.</span>
                            <ButtonLink href={`/dashboard/placements/${placementId}`} variant="secondary" size="sm">
                                Open placement record
                            </ButtonLink>
                        </CardContent>
                    </Card>
                )}

                {waitingOnReviewers.length > 0 && (
                    <ul className="space-y-1" aria-label="Reviewers yet to respond">
                        {waitingOnReviewers.map((row) => (
                            <li
                                key={row.reviewerUserId}
                                className={`rounded-md border px-3 py-2 text-sm ${row.overdue ? 'border-amber-200 bg-amber-50 text-amber-900' : 'border-stone-200 bg-stone-50 text-stone-700'}`}
                            >
                                {waitingOn(row)}
                                {row.nudgesSent > 0 &&
                                    ` · reminded ${row.nudgesSent} time${row.nudgesSent === 1 ? '' : 's'}`}
                            </li>
                        ))}
                    </ul>
                )}

                {held && (
                    <p className="rounded-md border border-amber-200 bg-amber-50 px-3 py-2 text-sm text-amber-900">
                        The &ldquo;not progressing&rdquo; email is on hold. Move this application to another stage
                        before it sends to cancel it.
                    </p>
                )}

                {submission.purgedAt ? (
                    <Card>
                        <CardContent className="py-10 text-center text-stone-500">
                            This submission&apos;s data was purged on{' '}
                            {new Date(submission.purgedAt).toLocaleDateString('en-AU')} (crypto-shredded). The audit
                            record of its handling is retained.
                        </CardContent>
                    </Card>
                ) : (
                    <>
                        <SignalsPanel submissionId={submission.id} signals={signals} canReview={canReviewSignals} />

                        {triage && triage.status !== 'no_criteria' && (
                            <Card>
                                <CardHeader>
                                    <CardTitle>Must-haves</CardTitle>
                                </CardHeader>
                                <CardContent>
                                    <TriageCriteria triage={triage} />
                                </CardContent>
                            </Card>
                        )}

                        <Card>
                            <CardHeader>
                                <CardTitle>Structured values</CardTitle>
                            </CardHeader>
                            <CardContent>
                                <dl className="divide-y divide-stone-100">
                                    {values.map((v) => (
                                        <div key={v.fieldId} className="flex justify-between gap-4 py-2 text-sm">
                                            <dt className="text-stone-600">
                                                {v.label}
                                                {v.sensitive && (
                                                    <Badge variant="amber" className="ml-2">
                                                        PII
                                                    </Badge>
                                                )}
                                            </dt>
                                            <dd className="font-medium">{v.value ?? 'Not provided'}</dd>
                                        </div>
                                    ))}
                                </dl>
                            </CardContent>
                        </Card>

                        <SubmissionClearanceCard
                            submissionId={submission.id}
                            clearance={clearance}
                            canAttest={canAttest}
                        />

                        <Card>
                            <CardHeader>
                                <CardTitle>Documents</CardTitle>
                            </CardHeader>
                            <CardContent>
                                {documents.length === 0 ? (
                                    <p className="text-sm text-stone-500">No documents uploaded.</p>
                                ) : (
                                    <ul className="space-y-2 text-sm">
                                        {documents.map((d) => (
                                            <li key={d.documentId} className="flex items-center justify-between">
                                                <span>
                                                    {d.label}: {d.fileName}
                                                </span>
                                                <span className="flex items-center gap-2">
                                                    <Badge variant={statusBadgeVariant(d.scanStatus)}>
                                                        {d.scanStatus}
                                                    </Badge>
                                                    {d.scanStatus === 'clean' && (
                                                        <a
                                                            href={`/documents/${d.documentId}/view`}
                                                            target="_blank"
                                                            rel="noreferrer"
                                                            className="inline-flex h-8 items-center rounded-md border border-stone-300 bg-white px-3 text-xs font-semibold text-stone-800 shadow-sm hover:bg-stone-50"
                                                        >
                                                            View in browser
                                                        </a>
                                                    )}
                                                </span>
                                            </li>
                                        ))}
                                    </ul>
                                )}
                                <p className="mt-3 text-xs text-stone-500">
                                    Documents render in-browser through an authorised, audited route. There are no
                                    public URLs and no bulk raw download.
                                </p>
                            </CardContent>
                        </Card>
                    </>
                )}

                {(feedback.length > 0 || canGiveFeedback) && (
                    <Card>
                        <CardHeader>
                            <CardTitle>Reviewer feedback</CardTitle>
                        </CardHeader>
                        <CardContent className="space-y-4">
                            {feedback.length > 0 && (
                                <ul className="divide-y divide-stone-100">
                                    {feedback.map((f) => (
                                        <li key={f.userId} className="space-y-1 py-2 text-sm">
                                            <div className="flex items-center gap-2">
                                                <span className="font-medium">{f.reviewerName}</span>
                                                <Badge variant={f.recommendation === 'recommend' ? 'green' : 'red'}>
                                                    {f.recommendation === 'recommend'
                                                        ? 'Recommends'
                                                        : "Doesn't recommend"}
                                                </Badge>
                                                <span className="tnum text-xs text-stone-400">
                                                    {new Date(f.updatedAt).toLocaleDateString('en-AU')}
                                                </span>
                                            </div>
                                            {f.note && <p className="whitespace-pre-line text-stone-700">{f.note}</p>}
                                        </li>
                                    ))}
                                </ul>
                            )}
                            {canGiveFeedback && !submission.purgedAt && (
                                <ActionForm
                                    action={`/dashboard/submissions/${submission.id}/feedback`}
                                    className="space-y-3"
                                >
                                    <div>
                                        <Label htmlFor="feedbackNote">Note for the recruiter (optional)</Label>
                                        <Textarea
                                            id="feedbackNote"
                                            name="note"
                                            rows={3}
                                            maxLength={2000}
                                            defaultValue={myNote ?? ''}
                                        />
                                    </div>
                                    <div className="flex flex-wrap gap-2">
                                        <Button type="submit" name="recommendation" value="recommend">
                                            Recommend
                                        </Button>
                                        <Button
                                            type="submit"
                                            name="recommendation"
                                            value="do_not_recommend"
                                            variant="secondary"
                                        >
                                            Don&apos;t recommend
                                        </Button>
                                    </div>
                                    <p className="text-xs text-stone-500">
                                        The recruiter decides the next step. Your note is encrypted.
                                    </p>
                                </ActionForm>
                            )}
                        </CardContent>
                    </Card>
                )}

                {courtesyLog.length > 0 && (
                    <Card>
                        <CardHeader>
                            <CardTitle>Courtesy messages</CardTitle>
                        </CardHeader>
                        <CardContent>
                            <ul className="divide-y divide-stone-100">
                                {courtesyLog.map((entry, index) => (
                                    <li key={index} className="flex flex-wrap justify-between gap-2 py-2 text-sm">
                                        <span>
                                            {COURTESY_KIND[entry.kind]}
                                            {entry.kind === 'reviewer_nudge' &&
                                                ` ${entry.reviewerName ?? 'a reviewer'}`}
                                        </span>
                                        <span className="tnum text-stone-500">{courtesyStatus(entry)}</span>
                                    </li>
                                ))}
                            </ul>
                        </CardContent>
                    </Card>
                )}

                {!submission.purgedAt && (
                    <ReferenceChecksCard checks={references} canRequest={canSetStatus && canRequestReferences} />
                )}

                {shares.length > 0 && (
                    <Card>
                        <CardHeader>
                            <CardTitle>Shared with</CardTitle>
                        </CardHeader>
                        <CardContent>
                            <ul className="divide-y divide-stone-100">
                                {shares.map((share) => (
                                    <li
                                        key={share.userId}
                                        className="flex items-center justify-between gap-3 py-2 text-sm"
                                    >
                                        <div className="min-w-0">
                                            <span className="font-medium">{share.name}</span>
                                            <span className="ml-2 text-stone-500">{share.email}</span>
                                            <span className="tnum ml-2 text-xs text-stone-400">
                                                since {new Date(share.createdAt).toLocaleDateString('en-AU')}
                                            </span>
                                        </div>
                                        <ActionForm
                                            action={`/dashboard/submissions/${submission.id}/shares/${share.userId}`}
                                            method="delete"
                                            confirm={{
                                                title: `Remove ${share.name}'s access?`,
                                                body: 'They can no longer open this application. You can share it with them again later.',
                                                confirmLabel: 'Remove access',
                                            }}
                                        >
                                            <Button
                                                type="submit"
                                                variant="ghost"
                                                size="sm"
                                                aria-label={`Remove access for ${share.email}`}
                                            >
                                                Remove
                                            </Button>
                                        </ActionForm>
                                    </li>
                                ))}
                            </ul>
                        </CardContent>
                    </Card>
                )}

                <div className="flex flex-wrap items-end gap-4">
                    {canSetStatus && (
                        <ActionForm
                            action={`/dashboard/submissions/${submission.id}`}
                            method="patch"
                            className="flex items-end gap-2"
                        >
                            <div>
                                <label htmlFor="status" className="mb-1.5 block text-sm font-medium">
                                    Set status
                                </label>
                                <Select id="status" name="status" defaultValue={submission.status}>
                                    <option value="received">Received</option>
                                    <option value="under_review">Under review</option>
                                    <option value="shortlisted">Shortlisted</option>
                                    <option value="interview">Interview</option>
                                    <option value="offer">Offer</option>
                                    <option value="accepted">Offer accepted</option>
                                    <option value="placed">Placed</option>
                                    <option value="follow_up">Follow up needed</option>
                                    <option value="declined">Not progressing</option>
                                    <option value="withdrawn">Withdrawn</option>
                                </Select>
                            </div>
                            <label className="flex items-center gap-2 pb-2 text-sm">
                                <input type="checkbox" name="hold_courtesy" />
                                Hold the &ldquo;not progressing&rdquo; email for 24 hours
                            </label>
                            <Button type="submit" variant="secondary">
                                Update
                            </Button>
                        </ActionForm>
                    )}

                    {reviewers.length > 0 && (
                        <ActionForm
                            action={`/dashboard/submissions/${submission.id}/shares`}
                            className="flex items-end gap-2"
                        >
                            <div>
                                <label htmlFor="reviewer" className="mb-1.5 block text-sm font-medium">
                                    Share with reviewer
                                </label>
                                <Select id="reviewer" name="user_id">
                                    {reviewers.map((reviewer) => (
                                        <option key={reviewer.userId} value={reviewer.userId}>
                                            {reviewer.name} ({reviewer.email})
                                        </option>
                                    ))}
                                </Select>
                            </div>
                            <Button type="submit" variant="secondary">
                                Share
                            </Button>
                        </ActionForm>
                    )}

                    {canDelete && !submission.purgedAt && (
                        <ActionForm
                            action={`/dashboard/submissions/${submission.id}`}
                            method="delete"
                            confirm={{
                                title: "Delete this application's data?",
                                body: "The application's answers and documents are crypto-shredded and cannot be recovered. A metadata-only audit record remains.",
                                confirmLabel: 'Delete permanently',
                            }}
                        >
                            <Button type="submit" variant="destructive">
                                Delete (crypto-shred)
                            </Button>
                        </ActionForm>
                    )}
                </div>
            </div>
        </AppShell>
    );
}
