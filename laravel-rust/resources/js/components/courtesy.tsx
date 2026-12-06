import { Link } from '@inertiajs/react';

import { ActionForm } from '@/components/action-form';
import { Badge, Button, Card, CardContent, CardHeader, CardTitle, Input, Label, Textarea } from '@/components/ui';
import { applicationStatusLabel } from '@/lib/application-status';

export interface CourtesySettings {
    enabled: boolean;
    candidateDeadlineDays: number;
    reviewerDeadlineDays: number;
    inProgressTemplate: string;
    notProgressingTemplate: string;
}

export interface OwedCandidate {
    submissionId: string;
    requestId: string;
    roleTitle: string;
    status: string;
    lastUpdateAt: string;
    businessDaysWaiting: number;
}

export interface WaitingReviewer {
    submissionId: string;
    requestId: string;
    roleTitle: string;
    reviewerUserId: string;
    reviewerName: string;
    sharedAt: string;
    businessDaysWaiting: number;
    overdue: boolean;
    nudgesSent: number;
}

export interface CourtesyOverview {
    guaranteeEnabled: boolean;
    candidateDeadlineDays: number;
    reviewerDeadlineDays: number;
    owed: OwedCandidate[];
    waiting: WaitingReviewer[];
}

export function businessDays(days: number) {
    return `${days} business day${days === 1 ? '' : 's'}`;
}

export function waitingOn(row: WaitingReviewer) {
    return `Waiting on ${row.reviewerName} for ${businessDays(row.businessDaysWaiting)}`;
}

function submissionHref(row: { requestId: string; submissionId: string }) {
    return `/dashboard/requests/${row.requestId}/submissions/${row.submissionId}`;
}

export function CourtesySettingsCard({ settings }: { settings: CourtesySettings }) {
    return (
        <Card>
            <CardHeader>
                <CardTitle>Candidate courtesy guarantee</CardTitle>
            </CardHeader>
            <CardContent>
                <ActionForm action="/dashboard/settings/courtesy" method="put" className="space-y-4">
                    <label className="flex items-start gap-2 text-sm">
                        <input type="checkbox" name="enabled" defaultChecked={settings.enabled} className="mt-1" />
                        <span>
                            Never leave a candidate without an answer. Recruvault emails candidates whose application
                            has stalled, tells them when they are not progressing, and reminds reviewers who have not
                            responded.
                        </span>
                    </label>
                    <div className="grid gap-4 sm:grid-cols-2">
                        <div>
                            <Label htmlFor="candidateDeadlineDays">Candidate update after (business days)</Label>
                            <Input
                                id="candidateDeadlineDays"
                                name="candidate_deadline_days"
                                type="number"
                                min={1}
                                max={60}
                                defaultValue={settings.candidateDeadlineDays}
                            />
                        </div>
                        <div>
                            <Label htmlFor="reviewerDeadlineDays">Reviewer reminder after (business days)</Label>
                            <Input
                                id="reviewerDeadlineDays"
                                name="reviewer_deadline_days"
                                type="number"
                                min={1}
                                max={30}
                                defaultValue={settings.reviewerDeadlineDays}
                            />
                        </div>
                    </div>
                    <p className="text-xs text-stone-500">
                        Weekends don&apos;t count. Public holidays are not excluded yet. Reviewers get at most three
                        reminders per application.
                    </p>
                    <div>
                        <Label htmlFor="inProgressTemplate">&ldquo;Still in progress&rdquo; message</Label>
                        <Textarea
                            id="inProgressTemplate"
                            name="in_progress_template"
                            rows={7}
                            maxLength={4000}
                            defaultValue={settings.inProgressTemplate}
                        />
                    </div>
                    <div>
                        <Label htmlFor="notProgressingTemplate">&ldquo;Not progressing&rdquo; message</Label>
                        <Textarea
                            id="notProgressingTemplate"
                            name="not_progressing_template"
                            rows={7}
                            maxLength={4000}
                            defaultValue={settings.notProgressingTemplate}
                        />
                    </div>
                    <p className="text-xs text-stone-500">
                        Use {'{first_name}'}, {'{role_title}'} and {'{org_name}'}. Messages carry no other personal
                        details. Clear a message to go back to the default wording.
                    </p>
                    <Button type="submit">Save courtesy guarantee</Button>
                </ActionForm>
            </CardContent>
        </Card>
    );
}

export function CourtesyDashboard({ courtesy }: { courtesy: CourtesyOverview }) {
    const overdue = courtesy.waiting.filter((row) => row.overdue).length;
    return (
        <section aria-labelledby="courtesy-heading" className="grid gap-5 lg:grid-cols-2">
            <h2 id="courtesy-heading" className="sr-only">
                Response times
            </h2>
            <Card className="overflow-hidden">
                <div className="flex items-start justify-between gap-3 border-b border-stone-100 px-5 py-4">
                    <div>
                        <h3 className="text-sm font-semibold text-stone-900">Candidates owed a response</h3>
                        <p className="mt-0.5 text-xs text-stone-500">
                            No stage change for {businessDays(courtesy.candidateDeadlineDays)} and no update sent
                            {courtesy.guaranteeEnabled ? '' : ' (courtesy guarantee is off)'}
                        </p>
                    </div>
                    <span className="tnum text-2xl font-semibold text-stone-950">{courtesy.owed.length}</span>
                </div>
                {courtesy.owed.length === 0 ? (
                    <p className="px-5 py-6 text-sm text-stone-500">Every candidate has heard from you recently.</p>
                ) : (
                    <ul className="divide-y divide-stone-100">
                        {courtesy.owed.slice(0, 8).map((row) => (
                            <li key={row.submissionId}>
                                <Link
                                    href={submissionHref(row)}
                                    className="flex items-center justify-between gap-3 px-5 py-3 text-sm hover:bg-stone-50 focus-visible:bg-stone-50 focus-visible:outline-2 focus-visible:outline-inset focus-visible:outline-accent"
                                >
                                    <span className="min-w-0">
                                        <span className="block truncate font-medium text-stone-900">
                                            {row.roleTitle}
                                        </span>
                                        <span className="text-xs text-stone-500">
                                            {applicationStatusLabel(row.status)}
                                        </span>
                                    </span>
                                    <Badge variant="amber">{businessDays(row.businessDaysWaiting)}</Badge>
                                </Link>
                            </li>
                        ))}
                    </ul>
                )}
            </Card>
            <Card className="overflow-hidden">
                <div className="flex items-start justify-between gap-3 border-b border-stone-100 px-5 py-4">
                    <div>
                        <h3 className="text-sm font-semibold text-stone-900">Waiting on reviewers</h3>
                        <p className="mt-0.5 text-xs text-stone-500">
                            Shared applications not yet opened or answered. Overdue after{' '}
                            {businessDays(courtesy.reviewerDeadlineDays)}.
                        </p>
                    </div>
                    <span className="tnum text-2xl font-semibold text-stone-950">{overdue}</span>
                </div>
                {courtesy.waiting.length === 0 ? (
                    <p className="px-5 py-6 text-sm text-stone-500">No reviewer is holding anything up.</p>
                ) : (
                    <ul className="divide-y divide-stone-100">
                        {courtesy.waiting.slice(0, 8).map((row) => (
                            <li key={`${row.submissionId}-${row.reviewerUserId}`}>
                                <Link
                                    href={submissionHref(row)}
                                    className="flex items-center justify-between gap-3 px-5 py-3 text-sm hover:bg-stone-50 focus-visible:bg-stone-50 focus-visible:outline-2 focus-visible:outline-inset focus-visible:outline-accent"
                                >
                                    <span className="min-w-0">
                                        <span className="block truncate font-medium text-stone-900">
                                            {row.roleTitle}
                                        </span>
                                        <span className="text-xs text-stone-500">{waitingOn(row)}</span>
                                    </span>
                                    <Badge variant={row.overdue ? 'red' : 'default'}>
                                        {row.overdue ? 'Overdue' : 'On time'}
                                    </Badge>
                                </Link>
                            </li>
                        ))}
                    </ul>
                )}
            </Card>
        </section>
    );
}
