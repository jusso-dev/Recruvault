import { ActionForm } from '@/components/action-form';
import { Badge, Button, Card, CardContent, CardHeader, CardTitle } from '@/components/ui';
import {
    REFERENCE_AUDIT_LABELS,
    REFEREE_STATUS_LABELS,
    refereeStatusVariant,
    type RefereeStatus,
} from '@/lib/references';

export interface ReferenceChecks {
    submissionId: string;
    requested: boolean;
    requestedAt: string | null;
    stageAllowsRequest: boolean;
    referees: {
        id: string;
        name: string;
        relationship: string;
        organisation: string;
        status: RefereeStatus;
        flags: string[];
        nominatedAt: string;
        respondedAt: string | null;
        declinedAt: string | null;
        remindersSent: number;
        purged: boolean;
        responses: { key: string; label: string; answer: string | null }[] | null;
    }[];
    audit: { action: string; actorType: string; at: string }[];
}

const ANSWER_LABELS: Record<string, string> = { yes: 'Yes', no: 'No', unsure: 'Prefer not to say' };

/** Referees for one application. Contact details are never sent to this page. */
export function ReferenceChecksCard({ checks, canRequest }: { checks: ReferenceChecks; canRequest: boolean }) {
    return (
        <Card>
            <CardHeader>
                <div className="flex items-center justify-between gap-3">
                    <CardTitle>Reference checks</CardTitle>
                    {checks.requestedAt && (
                        <span className="tnum text-xs text-stone-500">
                            Requested {new Date(checks.requestedAt).toLocaleDateString('en-AU')}
                        </span>
                    )}
                </div>
            </CardHeader>
            <CardContent className="space-y-5">
                {!checks.requested ? (
                    <div className="flex flex-col items-start gap-3 text-sm text-stone-600">
                        <p>
                            The candidate nominates their own referees after you ask. You&apos;ll see each
                            referee&apos;s name, organisation and relationship, their status, and their answers, but
                            never their contact details.
                        </p>
                        {canRequest && checks.stageAllowsRequest ? (
                            <ActionForm action={`/dashboard/submissions/${checks.submissionId}/reference-requests`}>
                                <Button type="submit" variant="secondary">
                                    Request references
                                </Button>
                            </ActionForm>
                        ) : (
                            <p className="text-xs text-stone-500">
                                References can be requested once the application reaches the interview stage.
                            </p>
                        )}
                    </div>
                ) : checks.referees.length === 0 ? (
                    <p className="text-sm text-stone-500">Waiting for the candidate to nominate referees.</p>
                ) : (
                    <ul className="space-y-4">
                        {checks.referees.map((referee) => (
                            <li key={referee.id} className="rounded-md border border-stone-200 p-4 text-sm">
                                <div className="flex flex-wrap items-start justify-between gap-2">
                                    <div>
                                        <p className="font-medium text-stone-900">{referee.name}</p>
                                        <p className="text-stone-500">
                                            {referee.relationship} · {referee.organisation}
                                        </p>
                                    </div>
                                    <div className="flex items-center gap-2">
                                        {referee.remindersSent > 0 && referee.status !== 'responded' && (
                                            <span className="text-xs text-stone-500">
                                                {referee.remindersSent} reminder{referee.remindersSent === 1 ? '' : 's'}{' '}
                                                sent
                                            </span>
                                        )}
                                        <Badge variant={refereeStatusVariant(referee.status)}>
                                            {REFEREE_STATUS_LABELS[referee.status]}
                                        </Badge>
                                    </div>
                                </div>
                                {referee.flags.length > 0 && (
                                    <ul className="mt-3 space-y-1">
                                        {referee.flags.map((flag) => (
                                            <li
                                                key={flag}
                                                className="rounded border border-amber-200 bg-amber-50 px-2 py-1 text-xs text-amber-900"
                                            >
                                                {flag}
                                            </li>
                                        ))}
                                    </ul>
                                )}
                                {referee.responses && (
                                    <dl className="mt-3 divide-y divide-stone-100 border-t border-stone-100">
                                        {referee.responses.map((r) => (
                                            <div key={r.key} className="py-2">
                                                <dt className="text-stone-600">{r.label}</dt>
                                                <dd className="mt-0.5 whitespace-pre-line font-medium text-stone-900">
                                                    {r.answer ? (ANSWER_LABELS[r.answer] ?? r.answer) : 'No answer'}
                                                </dd>
                                            </div>
                                        ))}
                                    </dl>
                                )}
                            </li>
                        ))}
                    </ul>
                )}

                {checks.audit.length > 0 && (
                    <details className="text-sm">
                        <summary className="cursor-pointer font-medium text-stone-700">Reference audit trail</summary>
                        <ol className="mt-2 space-y-1 text-xs text-stone-600">
                            {checks.audit.map((event, index) => (
                                <li key={`${event.action}-${index}`} className="flex justify-between gap-3">
                                    <span>{REFERENCE_AUDIT_LABELS[event.action] ?? event.action}</span>
                                    <span className="tnum text-stone-400">
                                        {new Date(event.at).toLocaleString('en-AU')}
                                    </span>
                                </li>
                            ))}
                        </ol>
                    </details>
                )}
                <p className="text-xs text-stone-500">
                    Flags are explanatory only. Referee contact details are not available to your organisation, in the
                    app or the API.
                </p>
            </CardContent>
        </Card>
    );
}
