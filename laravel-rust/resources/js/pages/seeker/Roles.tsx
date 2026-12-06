import { Form } from '@inertiajs/react';
import { BellRing, ShieldCheck } from 'lucide-react';

import { ActionForm } from '@/components/action-form';
import { AppShell, type Shell } from '@/components/app-shell';
import { RepresentationList, type RepresentationGrant } from '@/components/representation';
import { SeekerTalentPoolCard, type SeekerTalentPool } from '@/components/talent-pool';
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
    statusBadgeVariant,
} from '@/components/ui';
import { applicationStatusLabel, canWithdrawApplication } from '@/lib/application-status';
import {
    formatBasisPoints,
    formatCents,
    formatDate,
    rateUnitLabel,
    type Margin,
    type RateUnit,
} from '@/lib/placements';
import { formatSalaryRange, roleMetadataLabel } from '@/lib/role-metadata';

interface SharedPricing {
    payRateCents: number;
    rateUnit: string;
    marginCents: number;
    chargeRateCents: number;
    engagementEnd: string | null;
    gstNote: string | null;
}

const money = (cents: number) =>
    new Intl.NumberFormat('en-AU', { style: 'currency', currency: 'AUD' }).format(cents / 100);

interface RateSummary {
    rateUnit: RateUnit | null;
    payRateCents: number | null;
    margin: Margin | null;
    startDate: string | null;
    endDate: string | null;
    upcomingSteps: { effectiveOn: string; marginBasisPoints: number }[];
}

interface Role {
    id: string;
    title: string;
    description: string | null;
    orgName: string;
    location: string | null;
    employmentType: string | null;
    workArrangement: string | null;
    salaryMin: number | null;
    salaryMax: number | null;
    salaryPeriod: string | null;
    skills: string[];
    status: string;
    expiresAt: string | null;
    createdAt: string;
    saved: boolean;
    response: {
        id: string;
        status: string;
        lastUpdateAt: string | null;
        referencesRequested: boolean;
        pricing?: SharedPricing | null;
    } | null;
    rateSummary: RateSummary | null;
    matchScore: number | null;
}

function RateSummaryPanel({ summary }: { summary: RateSummary }) {
    return (
        <div className="mt-3 max-w-2xl rounded-md border border-stone-200 bg-stone-50 px-3 py-2 text-xs text-stone-700">
            <p className="font-semibold text-stone-900">Your rate summary</p>
            <dl className="tnum mt-1 grid gap-x-4 gap-y-1 sm:grid-cols-3">
                <div>
                    <dt className="text-stone-500">Pay rate</dt>
                    <dd>
                        {formatCents(summary.payRateCents)} {rateUnitLabel(summary.rateUnit)}
                    </dd>
                </div>
                <div>
                    <dt className="text-stone-500">Agency margin</dt>
                    <dd>
                        {summary.margin
                            ? `${formatCents(summary.margin.cents)} (${formatBasisPoints(summary.margin.basisPoints)})`
                            : '—'}
                    </dd>
                </div>
                <div>
                    <dt className="text-stone-500">End date</dt>
                    <dd>{formatDate(summary.endDate)}</dd>
                </div>
            </dl>
            {summary.upcomingSteps.length > 0 && (
                <ul className="mt-2 space-y-0.5">
                    {summary.upcomingSteps.map((step) => (
                        <li key={step.effectiveOn}>
                            From {formatDate(step.effectiveOn)} the margin drops to{' '}
                            {formatBasisPoints(step.marginBasisPoints)}.
                        </li>
                    ))}
                </ul>
            )}
        </div>
    );
}

interface Props {
    shell: Shell;
    roles: Role[];
    drafts: { title: string; orgName: string; updatedAt: string }[];
    alerts: {
        enabled: boolean;
        skills: string[];
        locations: string[];
        employmentTypes: string[];
        workArrangements: string[];
        minimumSalary: number | null;
    };
    locations: string[];
    filters: { q: string; location: string; employment: string; view: string; minSalary: string; sort: string };
    representations: RepresentationGrant[];
    talentPool: SeekerTalentPool;
}

function RoleRow({ role: request }: { role: Role }) {
    const isSaved = request.saved;
    const myResponse = request.response;
    const orgName = request.orgName;
    return (
        <li className="flex flex-col justify-between gap-3 py-3.5 text-sm sm:flex-row sm:items-center">
            <div className="min-w-0">
                <div className="font-semibold text-stone-900">{request.title}</div>
                <p className="mt-1 line-clamp-2 max-w-2xl text-sm leading-5 text-stone-600">
                    {request.description || 'Role details are available through your secure invitation.'}
                </p>
                <div className="tnum mt-2 flex flex-wrap gap-x-3 gap-y-1 text-xs text-stone-500">
                    <span>{orgName}</span>
                    {request.location && <span>{request.location}</span>}
                    {request.employmentType && <span>{roleMetadataLabel(request.employmentType)}</span>}
                    {request.workArrangement && <span>{roleMetadataLabel(request.workArrangement)}</span>}
                    {request.skills.length > 0 && <span>{request.skills.slice(0, 4).join(' · ')}</span>}
                    {formatSalaryRange(request.salaryMin, request.salaryMax, request.salaryPeriod) && (
                        <span>{formatSalaryRange(request.salaryMin, request.salaryMax, request.salaryPeriod)}</span>
                    )}
                    {request.expiresAt && <span>Closes {new Date(request.expiresAt).toLocaleDateString('en-AU')}</span>}
                    {myResponse && <span>{applicationStatusLabel(myResponse.status)}</span>}
                    {myResponse?.lastUpdateAt && (
                        <span>
                            {myResponse.status === 'declined' ? 'Not progressing' : 'Last update'} —{' '}
                            {new Date(myResponse.lastUpdateAt).toLocaleDateString('en-AU')}
                        </span>
                    )}
                </div>
                {myResponse?.pricing && (
                    <div className="mt-2 max-w-xl rounded-md border border-stone-200 bg-stone-50 p-2 text-xs">
                        <p className="font-medium text-stone-700">
                            Your engagement terms (shared under the BuyICT pricing-transparency rules)
                        </p>
                        <dl className="tnum mt-1 grid grid-cols-[auto_1fr] gap-x-4 gap-y-0.5">
                            <dt className="text-stone-500">Your pay rate</dt>
                            <dd>
                                {money(myResponse.pricing.payRateCents)} per {myResponse.pricing.rateUnit}
                            </dd>
                            <dt className="text-stone-500">Recruiter margin</dt>
                            <dd>
                                {money(myResponse.pricing.marginCents)} per {myResponse.pricing.rateUnit}
                            </dd>
                            <dt className="text-stone-500">Rate charged to the buyer</dt>
                            <dd>
                                {money(myResponse.pricing.chargeRateCents)} per {myResponse.pricing.rateUnit}
                            </dd>
                            <dt className="text-stone-500">Engagement end date</dt>
                            <dd>
                                {myResponse.pricing.engagementEnd
                                    ? new Date(`${myResponse.pricing.engagementEnd}T00:00:00`).toLocaleDateString(
                                          'en-AU',
                                      )
                                    : 'Not set yet'}
                            </dd>
                        </dl>
                    </div>
                )}
                {request.rateSummary && <RateSummaryPanel summary={request.rateSummary} />}
            </div>
            <div className="flex items-center gap-2">
                {request.matchScore != null && <Badge variant="green">{request.matchScore}% alert match</Badge>}
                <Badge variant={statusBadgeVariant(myResponse?.status ?? request.status)}>
                    {myResponse ? applicationStatusLabel(myResponse.status) : request.status.replace('_', ' ')}
                </Badge>
                {myResponse?.referencesRequested && (
                    <ButtonLink href={`/applications/${myResponse.id}/referees`} variant="secondary" size="sm">
                        Referees
                    </ButtonLink>
                )}
                {myResponse && canWithdrawApplication(myResponse.status) && (
                    <ActionForm
                        action={`/applications/${myResponse.id}/withdraw`}
                        confirm={{
                            title: `Withdraw from ${request.title}?`,
                            body: `${orgName} will see your application as withdrawn and stop progressing it. You cannot undo this; to be considered again, contact the recruiter.`,
                            confirmLabel: 'Withdraw application',
                        }}
                    >
                        <Button type="submit" variant="ghost" size="sm">
                            Withdraw
                        </Button>
                    </ActionForm>
                )}
                <ActionForm action={`/roles/${request.id}/save`}>
                    <Button type="submit" variant={isSaved ? 'secondary' : 'ghost'} size="sm">
                        {isSaved ? 'Saved' : 'Save role'}
                    </Button>
                </ActionForm>
            </div>
        </li>
    );
}

export default function Roles({
    shell,
    roles,
    drafts,
    alerts,
    locations,
    filters,
    representations,
    talentPool,
}: Props) {
    const applications = roles.filter((r) => r.response);
    const favourites = roles.filter((r) => r.saved && !r.response);
    const others = roles.filter((r) => !r.saved && !r.response);

    return (
        <AppShell title="Applications and roles" shell={shell}>
            <div className="max-w-5xl space-y-8">
                <header>
                    <p className="text-sm font-medium text-accent">Your job search</p>
                    <h1 className="mt-1 text-[1.9rem] font-semibold tracking-[-0.035em] text-stone-950">
                        Applications and roles
                    </h1>
                    <p className="mt-2 max-w-3xl text-sm leading-6 text-stone-500">
                        Track each application from draft to placement, then save relevant roles for later.
                    </p>
                </header>

                <Card>
                    <CardHeader>
                        <div className="flex flex-col justify-between gap-2 sm:flex-row sm:items-center">
                            <CardTitle className="flex items-center gap-2">
                                <BellRing className="h-4 w-4 text-accent" aria-hidden />
                                Matching job alerts
                            </CardTitle>
                            <Badge variant={alerts.enabled ? 'green' : 'default'}>
                                {alerts.enabled ? 'Subscribed' : 'Off'}
                            </Badge>
                        </div>
                    </CardHeader>
                    <CardContent>
                        <ActionForm action="/job-alerts" method="put" className="space-y-5">
                            <label className="flex items-start gap-3 rounded-md border border-stone-200 bg-stone-50/70 p-4">
                                <input
                                    type="checkbox"
                                    name="enabled"
                                    className="mt-1"
                                    defaultChecked={alerts.enabled}
                                />
                                <span>
                                    <span className="block text-sm font-semibold text-stone-900">
                                        Email me when a listed role matches
                                    </span>
                                    <span className="mt-1 block text-xs leading-5 text-stone-500">
                                        You stay anonymous. Recruiters do not receive your identity, profile, or
                                        documents unless you choose to respond through a secure application flow.
                                    </span>
                                </span>
                            </label>
                            <div className="grid gap-4 sm:grid-cols-2">
                                <div>
                                    <Label htmlFor="alert-skills">Skills and interests</Label>
                                    <Input
                                        id="alert-skills"
                                        name="skills"
                                        placeholder="Azure, React, incident response"
                                        defaultValue={alerts.skills.join(', ')}
                                    />
                                    <p className="mt-1 text-xs text-stone-500">
                                        Comma-separated. At least one is required when alerts are on.
                                    </p>
                                </div>
                                <div>
                                    <Label htmlFor="alert-locations">Preferred locations</Label>
                                    <Input
                                        id="alert-locations"
                                        name="locations"
                                        placeholder="Canberra, Sydney"
                                        defaultValue={alerts.locations.join(', ')}
                                    />
                                    <p className="mt-1 text-xs text-stone-500">Leave blank for any location.</p>
                                </div>
                            </div>
                            <div className="grid gap-5 sm:grid-cols-2">
                                <fieldset>
                                    <legend className="text-sm font-medium text-stone-700">Employment types</legend>
                                    <div className="mt-2 grid grid-cols-2 gap-2 text-sm text-stone-600">
                                        {[
                                            ['permanent', 'Permanent'],
                                            ['contract', 'Contract'],
                                            ['fixed_term', 'Fixed term'],
                                            ['casual', 'Casual'],
                                        ].map(([value, label]) => (
                                            <label key={value} className="flex items-center gap-2">
                                                <input
                                                    type="checkbox"
                                                    name="employment_types[]"
                                                    value={value}
                                                    defaultChecked={alerts.employmentTypes.includes(value)}
                                                />
                                                {label}
                                            </label>
                                        ))}
                                    </div>
                                </fieldset>
                                <fieldset>
                                    <legend className="text-sm font-medium text-stone-700">Work arrangements</legend>
                                    <div className="mt-2 grid grid-cols-2 gap-2 text-sm text-stone-600">
                                        {[
                                            ['on_site', 'On-site'],
                                            ['hybrid', 'Hybrid'],
                                            ['remote', 'Remote'],
                                        ].map(([value, label]) => (
                                            <label key={value} className="flex items-center gap-2">
                                                <input
                                                    type="checkbox"
                                                    name="work_arrangements[]"
                                                    value={value}
                                                    defaultChecked={alerts.workArrangements.includes(value)}
                                                />
                                                {label}
                                            </label>
                                        ))}
                                    </div>
                                </fieldset>
                            </div>
                            <div className="max-w-sm">
                                <Label htmlFor="alert-minimum-salary">Minimum salary or rate</Label>
                                <Input
                                    id="alert-minimum-salary"
                                    name="minimum_salary"
                                    type="number"
                                    min="0"
                                    step="1"
                                    placeholder="Any"
                                    defaultValue={alerts.minimumSalary ?? ''}
                                />
                            </div>
                            <div className="flex flex-col justify-between gap-4 border-t border-stone-100 pt-4 sm:flex-row sm:items-center">
                                <div className="flex items-start gap-2 text-xs leading-5 text-stone-500">
                                    <ShieldCheck className="mt-0.5 h-4 w-4 shrink-0 text-accent" aria-hidden />
                                    Alerts are deduplicated per role and capped at five in 24 hours. Turn the checkbox
                                    off and save to unsubscribe.
                                </div>
                                <Button type="submit">Save alert preferences</Button>
                            </div>
                        </ActionForm>
                    </CardContent>
                </Card>

                <Card>
                    <CardHeader>
                        <div className="flex flex-col justify-between gap-2 sm:flex-row sm:items-center">
                            <CardTitle>Find a role</CardTitle>
                            <span className="text-xs text-stone-500">
                                {roles.length} {roles.length === 1 ? 'result' : 'results'}
                            </span>
                        </div>
                    </CardHeader>
                    <CardContent>
                        <Form action="/roles" method="get" className="space-y-4">
                            <div className="grid gap-3 lg:grid-cols-[minmax(220px,1.5fr)_minmax(160px,1fr)_minmax(150px,0.8fr)]">
                                <div>
                                    <Label htmlFor="role-search">Keyword</Label>
                                    <Input
                                        id="role-search"
                                        name="q"
                                        type="search"
                                        placeholder="Title, skill, or organisation"
                                        defaultValue={filters.q}
                                    />
                                </div>
                                <div>
                                    <Label htmlFor="role-location">Location</Label>
                                    <Select id="role-location" name="location" defaultValue={filters.location}>
                                        <option value="">All locations</option>
                                        {locations.map((location) => (
                                            <option key={location} value={location}>
                                                {location}
                                            </option>
                                        ))}
                                    </Select>
                                </div>
                                <div>
                                    <Label htmlFor="role-employment">Employment</Label>
                                    <Select id="role-employment" name="employment" defaultValue={filters.employment}>
                                        <option value="">All types</option>
                                        <option value="permanent">Permanent</option>
                                        <option value="contract">Contract</option>
                                        <option value="fixed_term">Fixed term</option>
                                        <option value="casual">Casual</option>
                                    </Select>
                                </div>
                            </div>
                            <div className="grid gap-3 sm:grid-cols-2 lg:grid-cols-[minmax(150px,0.8fr)_minmax(150px,0.8fr)_minmax(180px,1fr)_auto] lg:items-end">
                                <div>
                                    <Label htmlFor="role-view">Show</Label>
                                    <Select id="role-view" name="view" defaultValue={filters.view}>
                                        <option value="all">All roles</option>
                                        <option value="applications">Applications</option>
                                        <option value="saved">Saved roles</option>
                                        <option value="available">Available roles</option>
                                    </Select>
                                </div>
                                <div>
                                    <Label htmlFor="role-salary">Minimum salary/rate</Label>
                                    <Input
                                        id="role-salary"
                                        name="min_salary"
                                        type="number"
                                        min="0"
                                        step="1"
                                        placeholder="Any"
                                        defaultValue={filters.minSalary}
                                    />
                                </div>
                                <div>
                                    <Label htmlFor="role-sort">Sort by</Label>
                                    <Select id="role-sort" name="sort" defaultValue={filters.sort}>
                                        <option value="recent">Most recent</option>
                                        <option value="oldest">Oldest</option>
                                        <option value="title">Title A to Z</option>
                                        <option value="salary">Salary/rate, high to low</option>
                                        <option value="closing">Closing soon</option>
                                    </Select>
                                </div>
                                <div className="flex gap-2">
                                    <Button type="submit">Apply filters</Button>
                                    <ButtonLink href="/roles" variant="ghost">
                                        Reset
                                    </ButtonLink>
                                </div>
                            </div>
                        </Form>
                    </CardContent>
                </Card>

                {drafts.length > 0 && (
                    <Card>
                        <CardHeader>
                            <div className="flex items-center justify-between gap-3">
                                <CardTitle>Drafts in progress</CardTitle>
                                <Badge variant="amber">{drafts.length} to finish</Badge>
                            </div>
                        </CardHeader>
                        <CardContent>
                            <ul className="divide-y divide-stone-100">
                                {drafts.map((d, i) => (
                                    <li
                                        key={i}
                                        className="flex flex-col justify-between gap-3 py-3 text-sm sm:flex-row sm:items-center"
                                    >
                                        <div className="min-w-0">
                                            <div className="truncate font-semibold text-stone-800">{d.title}</div>
                                            <div className="tnum text-stone-500">
                                                {d.orgName} · saved {new Date(d.updatedAt).toLocaleDateString('en-AU')}
                                            </div>
                                        </div>
                                        <Badge variant="amber">draft</Badge>
                                    </li>
                                ))}
                            </ul>
                            <p className="mt-3 text-xs text-stone-500">
                                Reopen the secure link we emailed you to finish and submit a draft before it expires.
                            </p>
                        </CardContent>
                    </Card>
                )}

                <Card>
                    <CardHeader>
                        <div className="flex items-center justify-between gap-3">
                            <CardTitle>Applications</CardTitle>
                            <Badge>{applications.length}</Badge>
                        </div>
                    </CardHeader>
                    <CardContent>
                        {applications.length === 0 ? (
                            <p className="text-sm text-stone-500">
                                You haven&apos;t submitted an application yet. Invited and available roles appear below.
                            </p>
                        ) : (
                            <ul className="divide-y divide-stone-100">
                                {applications.map((r) => (
                                    <RoleRow key={r.id} role={r} />
                                ))}
                            </ul>
                        )}
                    </CardContent>
                </Card>

                <Card>
                    <CardHeader>
                        <div className="flex items-center justify-between gap-3">
                            <CardTitle>Saved roles</CardTitle>
                            <Badge>{favourites.length}</Badge>
                        </div>
                    </CardHeader>
                    <CardContent>
                        {favourites.length === 0 ? (
                            <p className="text-sm text-stone-500">No favourites yet.</p>
                        ) : (
                            <ul className="divide-y divide-stone-100">
                                {favourites.map((r) => (
                                    <RoleRow key={r.id} role={r} />
                                ))}
                            </ul>
                        )}
                    </CardContent>
                </Card>

                <Card>
                    <CardHeader>
                        <div className="flex items-center justify-between gap-3">
                            <CardTitle>Available to you</CardTitle>
                            <Badge>{others.length}</Badge>
                        </div>
                    </CardHeader>
                    <CardContent>
                        {others.length === 0 ? (
                            <p className="text-sm text-stone-500">Nothing else right now.</p>
                        ) : (
                            <ul className="divide-y divide-stone-100">
                                {others.map((r) => (
                                    <RoleRow key={r.id} role={r} />
                                ))}
                            </ul>
                        )}
                    </CardContent>
                </Card>

                <Card>
                    <CardContent>
                        <RepresentationList grants={representations} />
                    </CardContent>
                </Card>
                <SeekerTalentPoolCard pool={talentPool} />
            </div>
        </AppShell>
    );
}
