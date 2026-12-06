import { Link } from '@inertiajs/react';
import { useState } from 'react';

import { ActionForm } from '@/components/action-form';
import { Badge, Button, Card, CardContent, CardHeader, CardTitle, Label, Textarea } from '@/components/ui';

/* Must-have triage and integrity signals. Both assist a human reviewer: nothing here rejects,
 * hides for good, or ranks an application. Wording stays neutral ("worth checking"). */

export type TriageFilter = 'all' | 'meets' | 'missing';

export interface Triage {
    status: 'no_criteria' | 'meets' | 'missing';
    criteria: { kind: string; met: boolean; reason: string }[];
}

export interface Signal {
    id: string;
    kind: string;
    severity: 'info' | 'warn';
    explanation: string;
    status: 'open' | 'reviewed' | 'dismissed';
    reviewNote: string | null;
    reviewedAt: string | null;
    related: { submissionId: string; requestId: string }[];
    hiddenRelated: number;
}

const SIGNAL_TITLES: Record<string, string> = {
    duplicate_resume: 'Same resume file as another applicant',
    shared_phone: 'Mobile number shared with another applicant',
    shared_email: 'Email address used by another account',
    account_email_mismatch: 'Signed-in account differs from the link address',
    same_network_burst: 'Several applications from one network',
};

const CRITERION_LABELS: Record<string, string> = {
    min_clearance: 'Clearance',
};

export function TriageCriteria({ triage }: { triage: Triage | null | undefined }) {
    if (!triage || triage.status === 'no_criteria') return null;
    return (
        <ul className="mt-1 space-y-0.5 text-xs">
            {triage.criteria.map((c) => (
                <li key={c.kind} className={c.met ? 'text-emerald-800' : 'text-amber-800'}>
                    <span className="font-medium">
                        {c.met ? 'Meets' : 'Missing'} · {CRITERION_LABELS[c.kind] ?? c.kind}:
                    </span>{' '}
                    {c.reason}
                </li>
            ))}
        </ul>
    );
}

export function TriageTabs({
    roleId,
    active,
    counts,
}: {
    roleId: string;
    active: TriageFilter;
    counts: { all: number; meets: number; missing: number };
}) {
    const tabs: { key: TriageFilter; label: string }[] = [
        { key: 'all', label: `All (${counts.all})` },
        { key: 'meets', label: `Meets all must-haves (${counts.meets})` },
        { key: 'missing', label: `Missing one or more (${counts.missing})` },
    ];
    return (
        <nav aria-label="Filter by must-haves" className="flex flex-wrap gap-1 text-xs">
            {tabs.map((tab) => (
                <Link
                    key={tab.key}
                    href={`/dashboard/requests/${roleId}${tab.key === 'all' ? '' : `?triage=${tab.key}`}`}
                    preserveScroll
                    aria-current={active === tab.key ? 'page' : undefined}
                    className={
                        active === tab.key
                            ? 'rounded-md bg-stone-900 px-2.5 py-1 font-semibold text-stone-50'
                            : 'rounded-md border border-stone-300 px-2.5 py-1 font-medium text-stone-700 hover:bg-stone-50'
                    }
                >
                    {tab.label}
                </Link>
            ))}
        </nav>
    );
}

function SignalActions({ submissionId, signal }: { submissionId: string; signal: Signal }) {
    const [dismissing, setDismissing] = useState(false);
    const action = `/dashboard/submissions/${submissionId}/signals/${signal.id}`;
    const noteId = `signal-note-${signal.id}`;

    if (dismissing) {
        return (
            <ActionForm action={action} method="patch" className="mt-3 space-y-2">
                <input type="hidden" name="status" value="dismissed" />
                <div>
                    <Label htmlFor={noteId}>Why isn&apos;t this relevant?</Label>
                    <Textarea id={noteId} name="note" required maxLength={1000} />
                </div>
                <div className="flex gap-2">
                    <Button type="submit" size="sm" variant="secondary">
                        Dismiss with note
                    </Button>
                    <Button type="button" size="sm" variant="ghost" onClick={() => setDismissing(false)}>
                        Cancel
                    </Button>
                </div>
            </ActionForm>
        );
    }

    return (
        <div className="mt-3 flex gap-2">
            <ActionForm action={action} method="patch">
                <input type="hidden" name="status" value="reviewed" />
                <Button type="submit" size="sm" variant="secondary">
                    Mark reviewed
                </Button>
            </ActionForm>
            <Button type="button" size="sm" variant="ghost" onClick={() => setDismissing(true)}>
                Dismiss as not relevant
            </Button>
        </div>
    );
}

export function SignalsPanel({
    submissionId,
    signals,
    canReview,
}: {
    submissionId: string;
    signals: Signal[];
    canReview: boolean;
}) {
    return (
        <Card>
            <CardHeader>
                <CardTitle>Signals</CardTitle>
            </CardHeader>
            <CardContent>
                {signals.length === 0 ? (
                    <p className="text-sm text-stone-500">Nothing worth checking was found for this application.</p>
                ) : (
                    <ul className="divide-y divide-stone-100">
                        {signals.map((signal) => (
                            <li key={signal.id} className="py-3 first:pt-0 last:pb-0">
                                <div className="flex flex-wrap items-center gap-2">
                                    <span className="text-sm font-semibold">
                                        {SIGNAL_TITLES[signal.kind] ?? 'Worth checking'}
                                    </span>
                                    <Badge variant={signal.severity === 'warn' ? 'amber' : 'blue'}>
                                        {signal.severity === 'warn' ? 'Worth checking' : 'For information'}
                                    </Badge>
                                    {signal.status !== 'open' && (
                                        <Badge>{signal.status === 'reviewed' ? 'Reviewed' : 'Dismissed'}</Badge>
                                    )}
                                </div>
                                <p className="mt-1 text-sm leading-6 text-stone-700">{signal.explanation}</p>
                                {(signal.related.length > 0 || signal.hiddenRelated > 0) && (
                                    <p className="mt-1 text-xs text-stone-500">
                                        Related:{' '}
                                        {signal.related.map((r, i) => (
                                            <span key={r.submissionId}>
                                                {i > 0 && ', '}
                                                <Link
                                                    href={`/dashboard/requests/${r.requestId}/submissions/${r.submissionId}`}
                                                    className="underline underline-offset-2"
                                                >
                                                    application {i + 1}
                                                </Link>
                                            </span>
                                        ))}
                                        {signal.hiddenRelated > 0 &&
                                            `${signal.related.length > 0 ? ', plus ' : ''}${signal.hiddenRelated} you don't have access to`}
                                    </p>
                                )}
                                {signal.status === 'dismissed' && signal.reviewNote && (
                                    <p className="mt-1 text-xs text-stone-500">Note: {signal.reviewNote}</p>
                                )}
                                {canReview && signal.status === 'open' && (
                                    <SignalActions submissionId={submissionId} signal={signal} />
                                )}
                            </li>
                        ))}
                    </ul>
                )}
                <p className="mt-3 text-xs text-stone-500">
                    Signals are prompts for a person to check, not decisions. They never reject or rank an application.
                </p>
            </CardContent>
        </Card>
    );
}
