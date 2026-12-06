import { Users } from 'lucide-react';

import { ActionForm } from '@/components/action-form';
import { Badge, Button, Card, CardContent, CardHeader, CardTitle, Input, Label, Select } from '@/components/ui';

export interface PoolDefaults {
    skills: string[];
    locations: string[];
    clearanceLevel: string | null;
}

export interface PoolOptIn {
    id: string;
    orgId: string;
    orgName: string;
    state: 'active' | 'expired' | 'revoked';
    skills: string[];
    locations: string[];
    clearanceLevel: string | null;
    availability: string | null;
    grantedAt: string;
    expiresAt: string;
    revokedAt: string | null;
}

export interface SeekerTalentPool {
    optIns: PoolOptIn[];
    eligible: { orgId: string; orgName: string; optedIn: boolean }[];
    defaults: PoolDefaults;
}

export const CLEARANCE_OPTIONS: [string, string][] = [
    ['none', 'None'],
    ['baseline', 'Baseline'],
    ['nv1', 'NV1'],
    ['nv2', 'NV2'],
    ['pv', 'PV'],
    ['tspa', 'TS-PA'],
];

export const AVAILABILITY_OPTIONS: [string, string][] = [
    ['immediately', 'Available now'],
    ['within_a_month', 'Within a month'],
    ['within_three_months', 'Within three months'],
    ['open_to_conversations', 'Open to conversations'],
];

export function clearanceLabel(code: string | null): string {
    return CLEARANCE_OPTIONS.find(([value]) => value === code)?.[1] ?? 'Not shared';
}

export function availabilityLabel(code: string | null): string | null {
    return AVAILABILITY_OPTIONS.find(([value]) => value === code)?.[1] ?? null;
}

const date = (at: string) => new Date(at).toLocaleDateString('en-AU');

/** The "keep me in mind" form. Everything here is what the organisation will see, nothing more. */
export function OptInForm({ orgId, orgName, defaults }: { orgId: string; orgName: string; defaults: PoolDefaults }) {
    const id = (name: string) => `pool-${orgId}-${name}`;
    return (
        <ActionForm action="/talent-pool" className="space-y-4">
            <input type="hidden" name="org_id" value={orgId} />
            <p className="text-sm leading-6 text-stone-600">
                {orgName} will see only what you enter below when a new role may suit you, never your name, email, or
                documents. A recruiter may then send you a secure link to apply. This lasts 12 months, and you can
                withdraw at any time.
            </p>
            <div className="grid gap-4 sm:grid-cols-2">
                <div>
                    <Label htmlFor={id('skills')}>Skills to share</Label>
                    <Input
                        id={id('skills')}
                        name="skills"
                        required
                        placeholder="Azure, React, incident response"
                        defaultValue={defaults.skills.join(', ')}
                    />
                    <p className="mt-1 text-xs text-stone-500">Comma-separated. At least one.</p>
                </div>
                <div>
                    <Label htmlFor={id('locations')}>Locations to share</Label>
                    <Input
                        id={id('locations')}
                        name="locations"
                        placeholder="Canberra, Sydney"
                        defaultValue={defaults.locations.join(', ')}
                    />
                    <p className="mt-1 text-xs text-stone-500">Leave blank for any location.</p>
                </div>
                <div>
                    <Label htmlFor={id('clearance')}>Clearance level to share</Label>
                    <Select id={id('clearance')} name="clearance_level" defaultValue={defaults.clearanceLevel ?? ''}>
                        <option value="">Don&apos;t share</option>
                        {CLEARANCE_OPTIONS.map(([value, label]) => (
                            <option key={value} value={value}>
                                {label}
                            </option>
                        ))}
                    </Select>
                </div>
                <div>
                    <Label htmlFor={id('availability')}>Availability</Label>
                    <Select id={id('availability')} name="availability" defaultValue="">
                        <option value="">Don&apos;t share</option>
                        {AVAILABILITY_OPTIONS.map(([value, label]) => (
                            <option key={value} value={value}>
                                {label}
                            </option>
                        ))}
                    </Select>
                </div>
            </div>
            <Button type="submit">Keep me in mind at {orgName}</Button>
        </ActionForm>
    );
}

function OptInRow({ optIn }: { optIn: PoolOptIn }) {
    const shared = [
        optIn.skills.join(', '),
        optIn.locations.length > 0 ? optIn.locations.join(', ') : null,
        optIn.clearanceLevel ? `Clearance ${clearanceLabel(optIn.clearanceLevel)}` : null,
        availabilityLabel(optIn.availability),
    ].filter(Boolean);
    return (
        <li className="flex flex-col justify-between gap-3 py-3 text-sm sm:flex-row sm:items-center">
            <div className="min-w-0">
                <div className="font-semibold text-stone-900">{optIn.orgName}</div>
                <p className="mt-1 text-xs leading-5 text-stone-500">Shared: {shared.join(' · ')}</p>
                <p className="tnum mt-0.5 text-xs text-stone-500">
                    {optIn.state === 'active' && `Until ${date(optIn.expiresAt)}`}
                    {optIn.state === 'expired' && `Lapsed ${date(optIn.expiresAt)}`}
                    {optIn.state === 'revoked' && optIn.revokedAt && `Withdrawn ${date(optIn.revokedAt)}`}
                </p>
            </div>
            <div className="flex items-center gap-2">
                <Badge variant={optIn.state === 'active' ? 'green' : 'default'}>
                    {optIn.state === 'active' ? 'Active' : optIn.state === 'expired' ? 'Lapsed' : 'Withdrawn'}
                </Badge>
                {optIn.state !== 'revoked' && (
                    <ActionForm action={`/talent-pool/${optIn.id}`} method="patch">
                        <Button type="submit" variant="secondary" size="sm">
                            Renew 12 months
                        </Button>
                    </ActionForm>
                )}
                {optIn.state === 'active' && (
                    <ActionForm
                        action={`/talent-pool/${optIn.id}`}
                        method="delete"
                        confirm={{
                            title: `Stop ${optIn.orgName} contacting you?`,
                            body: `${optIn.orgName} will no longer see you as a possible fit for new roles. Applications you have already made are not affected.`,
                            confirmLabel: 'Withdraw',
                        }}
                    >
                        <Button type="submit" variant="ghost" size="sm">
                            Withdraw
                        </Button>
                    </ActionForm>
                )}
            </div>
        </li>
    );
}

/** "Organisations that can contact me about future roles", with renew, withdraw, and new opt-ins. */
export function SeekerTalentPoolCard({ pool }: { pool: SeekerTalentPool }) {
    const held = new Set(pool.optIns.filter((o) => o.state === 'active').map((o) => o.orgId));
    const offers = pool.eligible.filter((org) => !held.has(org.orgId));
    return (
        <Card>
            <CardHeader>
                <div className="flex items-center justify-between gap-3">
                    <CardTitle className="flex items-center gap-2">
                        <Users className="h-4 w-4 text-accent" aria-hidden />
                        Organisations that can contact me about future roles
                    </CardTitle>
                    <Badge>{held.size}</Badge>
                </div>
            </CardHeader>
            <CardContent className="space-y-5">
                {pool.optIns.length === 0 ? (
                    <p className="text-sm text-stone-500">
                        None. Organisations you have applied to cannot find you for new roles unless you choose to let
                        them.
                    </p>
                ) : (
                    <ul className="divide-y divide-stone-100">
                        {pool.optIns.map((o) => (
                            <OptInRow key={o.id} optIn={o} />
                        ))}
                    </ul>
                )}
                {offers.length > 0 && (
                    <details className="rounded-md border border-stone-200 bg-stone-50/70 p-4">
                        <summary className="cursor-pointer text-sm font-semibold text-stone-800">
                            Let an organisation you applied to keep you in mind
                        </summary>
                        <div className="mt-4 space-y-6">
                            {offers.map((org) => (
                                <OptInForm
                                    key={org.orgId}
                                    orgId={org.orgId}
                                    orgName={org.orgName}
                                    defaults={pool.defaults}
                                />
                            ))}
                        </div>
                    </details>
                )}
            </CardContent>
        </Card>
    );
}

export interface PoolSuggestion {
    id: string;
    score: number;
    matchedSkills: string[];
    sharedSkills: string[];
    sharedLocations: string[];
    clearanceLevel: string | null;
    clearanceRequired: string | null;
    clearanceMet: boolean | null;
    availability: string | null;
    lastAppliedAt: string | null;
    why: string;
}

export interface RoleTalentPool {
    suggestions: PoolSuggestion[];
    nudge: boolean;
    clearanceRequired: string | null;
}

function ClearanceFit({ s }: { s: PoolSuggestion }) {
    if (!s.clearanceRequired) {
        return <span>Clearance {clearanceLabel(s.clearanceLevel)}</span>;
    }
    return (
        <span className={s.clearanceMet ? 'text-emerald-800' : 'text-amber-800'}>
            Clearance {clearanceLabel(s.clearanceLevel)} vs {clearanceLabel(s.clearanceRequired)} required
        </span>
    );
}

/** The role page's "previously engaged candidates" panel. A ranked list for a person to act on. */
export function RoleTalentPoolPanel({ roleId, pool }: { roleId: string; pool: RoleTalentPool }) {
    const n = pool.suggestions.length;
    return (
        <Card>
            <CardHeader>
                <div className="flex flex-col justify-between gap-3 sm:flex-row sm:items-center">
                    <CardTitle className="flex items-center gap-2">
                        <Users className="h-4 w-4 text-accent" aria-hidden />
                        Previously engaged candidates who may fit ({n})
                    </CardTitle>
                    <ActionForm action={`/dashboard/requests/${roleId}/pool-suggestions`}>
                        <Button type="submit" variant="ghost" size="sm">
                            Check talent pool
                        </Button>
                    </ActionForm>
                </div>
            </CardHeader>
            <CardContent className="space-y-4">
                <p className="text-xs leading-5 text-stone-500">
                    Past applicants who asked to be kept in mind for future roles. You see only what each person chose
                    to share. Suggestions are a starting point for your judgement: nobody is contacted unless you invite
                    them.
                </p>
                <ActionForm
                    action={`/dashboard/requests/${roleId}/clearance`}
                    method="put"
                    className="flex max-w-md items-end gap-2"
                >
                    <div className="flex-1">
                        <Label htmlFor="clearanceRequired">Clearance this role needs</Label>
                        <Select
                            id="clearanceRequired"
                            name="clearance_required"
                            defaultValue={pool.clearanceRequired ?? ''}
                        >
                            <option value="">Not stated</option>
                            {CLEARANCE_OPTIONS.map(([value, label]) => (
                                <option key={value} value={value}>
                                    {label}
                                </option>
                            ))}
                        </Select>
                    </div>
                    <Button type="submit" variant="secondary">
                        Save
                    </Button>
                </ActionForm>
                {n === 0 ? (
                    <p className="text-sm text-stone-500">No one in your talent pool fits this role yet.</p>
                ) : (
                    <ul className="divide-y divide-stone-100">
                        {pool.suggestions.map((s) => (
                            <li key={s.id} className="flex flex-col justify-between gap-3 py-3 text-sm lg:flex-row">
                                <div className="min-w-0 space-y-1">
                                    <div className="flex flex-wrap gap-1.5">
                                        {s.matchedSkills.map((skill) => (
                                            <Badge key={skill} variant="green">
                                                {skill}
                                            </Badge>
                                        ))}
                                    </div>
                                    <div className="tnum flex flex-wrap gap-x-3 gap-y-1 text-xs text-stone-500">
                                        <ClearanceFit s={s} />
                                        {s.sharedLocations.length > 0 && <span>{s.sharedLocations.join(', ')}</span>}
                                        {availabilityLabel(s.availability) && (
                                            <span>{availabilityLabel(s.availability)}</span>
                                        )}
                                        {s.lastAppliedAt && <span>Last applied {date(s.lastAppliedAt)}</span>}
                                    </div>
                                    <p className="text-xs leading-5 text-stone-600">
                                        <span className="font-medium text-stone-700">Why suggested: </span>
                                        {s.why}
                                    </p>
                                </div>
                                <div className="flex shrink-0 items-start gap-2">
                                    <ActionForm action={`/dashboard/pool-suggestions/${s.id}/invitations`}>
                                        <Button type="submit" size="sm">
                                            Invite to apply
                                        </Button>
                                    </ActionForm>
                                    <ActionForm action={`/dashboard/pool-suggestions/${s.id}`} method="delete">
                                        <Button type="submit" variant="ghost" size="sm">
                                            Not for this role
                                        </Button>
                                    </ActionForm>
                                </div>
                            </li>
                        ))}
                    </ul>
                )}
            </CardContent>
        </Card>
    );
}

/** The calm "before you advertise" notice. */
export function PoolNudge({ count }: { count: number }) {
    return (
        <div role="status" className="rounded-md border border-stone-200 bg-stone-50 px-4 py-3 text-sm text-stone-700">
            {count === 1 ? '1 person' : `${count} people`} in your talent pool may fit. Invite them before advertising.
        </div>
    );
}
