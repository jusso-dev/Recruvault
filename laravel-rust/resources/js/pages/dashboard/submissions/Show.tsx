import { ActionForm } from '@/components/action-form';
import { AppShell, type Shell } from '@/components/app-shell';
import { Badge, Button, Card, CardContent, CardHeader, CardTitle, Select, statusBadgeVariant } from '@/components/ui';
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
    signals: Signal[];
    triage: Triage | null;
    canReviewSignals: boolean;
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
    signals,
    triage,
    canReviewSignals,
}: Props) {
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
