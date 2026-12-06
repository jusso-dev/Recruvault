import { ActionForm } from '@/components/action-form';
import { Badge, Button } from '@/components/ui';

export type RepresentationState = 'active' | 'revoked' | 'expired' | 'missing';

export interface RepresentationStatus {
    required: boolean;
    status: RepresentationState;
    duplicate: boolean;
    opportunityRef: string | null;
    grantedAt: string | null;
    expiresAt: string | null;
}

export interface RepresentationGrant {
    id: string;
    orgName: string;
    roleTitle: string;
    scope: 'role' | 'opportunity';
    opportunityRef: string | null;
    grantedAt: string;
    expiresAt: string | null;
    revokedAt: string | null;
    status: Exclude<RepresentationState, 'missing'>;
}

const LABELS: Record<RepresentationState, string> = {
    active: 'Consent active',
    revoked: 'Consent revoked',
    expired: 'Consent expired',
    missing: 'No consent',
};

const VARIANTS: Record<RepresentationState, 'green' | 'red' | 'amber' | 'default'> = {
    active: 'green',
    revoked: 'red',
    expired: 'amber',
    missing: 'default',
};

export function RepresentationBadge({ status }: { status: RepresentationState }) {
    return <Badge variant={VARIANTS[status]}>{LABELS[status]}</Badge>;
}

export function DuplicateBadge() {
    return (
        <Badge variant="amber" title="Another representation exists for this opportunity">
            Duplicate warning
        </Badge>
    );
}

const date = (value: string) => new Date(value).toLocaleDateString('en-AU');

/** The candidate's "Who can represent me" list, with revoke. */
export function RepresentationList({ grants }: { grants: RepresentationGrant[] }) {
    return (
        <section aria-labelledby="representation-heading" className="space-y-3">
            <div>
                <h2 id="representation-heading" className="text-base font-semibold">
                    Who can represent me
                </h2>
                <p className="text-sm text-stone-500">
                    Agencies you have allowed to put you forward for a role or buyer opportunity. Revoke any of them at
                    any time.
                </p>
            </div>
            {grants.length === 0 ? (
                <p className="text-sm text-stone-500">You haven&apos;t given any agency the right to represent you.</p>
            ) : (
                <ul className="divide-y divide-stone-100 rounded-lg border border-stone-200 bg-white text-sm">
                    {grants.map((grant) => (
                        <li key={grant.id} className="flex flex-wrap items-center justify-between gap-3 p-3">
                            <div className="min-w-0">
                                <p className="font-medium">{grant.orgName}</p>
                                <p className="text-stone-600">
                                    {grant.roleTitle}
                                    {grant.opportunityRef && (
                                        <span className="ml-2 font-mono text-xs">{grant.opportunityRef}</span>
                                    )}
                                </p>
                                <p className="tnum text-xs text-stone-500">
                                    Given {date(grant.grantedAt)}
                                    {grant.expiresAt && ` · ends ${date(grant.expiresAt)}`}
                                    {grant.revokedAt && ` · revoked ${date(grant.revokedAt)}`}
                                </p>
                            </div>
                            <div className="flex items-center gap-2">
                                <RepresentationBadge status={grant.status} />
                                {grant.status === 'active' && (
                                    <ActionForm
                                        action={`/representation-consents/${grant.id}`}
                                        method="delete"
                                        confirm={{
                                            title: `Revoke ${grant.orgName}'s right to represent you?`,
                                            body: 'They can no longer move your application forward for this role or opportunity. You can give consent again through a new secure link.',
                                            confirmLabel: 'Revoke consent',
                                        }}
                                    >
                                        <Button
                                            type="submit"
                                            variant="secondary"
                                            size="sm"
                                            aria-label={`Revoke ${grant.orgName}'s right to represent you for ${grant.roleTitle}`}
                                        >
                                            Revoke
                                        </Button>
                                    </ActionForm>
                                )}
                            </div>
                        </li>
                    ))}
                </ul>
            )}
        </section>
    );
}
