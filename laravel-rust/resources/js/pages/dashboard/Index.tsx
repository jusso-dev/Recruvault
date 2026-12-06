import { Link } from '@inertiajs/react';
import { ArrowUpRight, ChevronRight, CircleAlert, FilePlus2, Inbox } from 'lucide-react';

import { AppShell, type Shell } from '@/components/app-shell';
import { PlacementAlerts } from '@/components/placement-alerts';
import { CourtesyDashboard, type CourtesyOverview } from '@/components/courtesy';
import { DistributionChart, MetricLedger, TrendChart, type DistributionItem } from '@/components/dashboard-visuals';
import { RfqCountdownBadge, SlotsUsed, type RfqCountdown } from '@/components/rfq';
import { Badge, ButtonLink, Card, CardContent, statusBadgeVariant } from '@/components/ui';
import { applicationStatusLabel } from '@/lib/application-status';
import type { PlacementAlerts as PlacementAlertsData } from '@/lib/placements';

const DOT: Record<string, string> = {
    green: 'bg-emerald-500',
    amber: 'bg-amber-500',
    red: 'bg-red-500',
    blue: 'bg-sky-500',
    default: 'bg-stone-400',
};

interface Role {
    id: string;
    title: string;
    status: string;
    listed: boolean;
    expiresAt: string | null;
    candidates: number;
    received: number;
}

interface Shared {
    submissionId: string;
    requestId: string;
    requestTitle: string;
    status: string;
    purged: boolean;
    sharedAt: string;
}

interface Props {
    shell: Shell;
    today: string;
    orgName: string;
    canCreate: boolean;
    canAudit: boolean;
    placementAlerts: PlacementAlertsData;
    showShared: boolean;
    roles: Role[];
    shared: Shared[];
    courtesy: CourtesyOverview | null;
    activity: { start: string; value: number }[];
    metrics: {
        activeRoles: number;
        candidates: number;
        awaitingAction: number;
        placements: number;
        closingSoon: number;
    };
    distribution: DistributionItem[];
    openRfqs: {
        id: string;
        title: string;
        buyerAgency: string | null;
        maxCandidates: number;
        slotsUsed: number;
        countdown: RfqCountdown | null;
    }[];
}

export default function DashboardIndex({
    shell,
    today,
    orgName,
    canCreate,
    canAudit,
    placementAlerts,
    showShared,
    roles,
    shared,
    courtesy,
    activity,
    metrics,
    distribution,
    openRfqs,
}: Props) {
    const points = activity.map((week) => ({
        label: new Date(week.start).toLocaleDateString('en-AU', { day: 'numeric', month: 'short' }),
        value: week.value,
    }));
    const thisWeek = activity.at(-1)?.value ?? 0;

    return (
        <AppShell title="Dashboard" shell={shell}>
            <div className="space-y-8">
                <header className="flex flex-col justify-between gap-4 sm:flex-row sm:items-end">
                    <div>
                        <p className="text-sm font-medium text-accent">
                            {new Date(today).toLocaleDateString('en-AU', {
                                weekday: 'long',
                                day: 'numeric',
                                month: 'long',
                            })}
                        </p>
                        <h1 className="mt-1 text-[1.9rem] font-semibold tracking-[-0.035em] text-stone-950">
                            Placement dashboard
                        </h1>
                        <p className="mt-1 max-w-2xl text-sm text-stone-500">
                            Open roles, candidate progress, and placement activity across {orgName}.
                        </p>
                    </div>
                    {canCreate && (
                        <ButtonLink href="/dashboard/requests/new" className="w-full sm:w-auto">
                            <FilePlus2 className="h-4 w-4" aria-hidden />
                            New role
                        </ButtonLink>
                    )}
                </header>

                <PlacementAlerts alerts={placementAlerts} />

                <MetricLedger
                    items={[
                        {
                            label: 'Active roles',
                            value: metrics.activeRoles,
                            detail: `${roles.length} roles total`,
                        },
                        {
                            label: 'Candidates in pipeline',
                            value: metrics.candidates,
                            detail: `${thisWeek} added this week`,
                            tone: thisWeek > 0 ? 'positive' : 'default',
                        },
                        {
                            label: 'Needs action',
                            value: metrics.awaitingAction,
                            detail: metrics.awaitingAction > 0 ? 'review or follow up' : 'queue clear',
                            tone: metrics.awaitingAction > 0 ? 'attention' : 'positive',
                        },
                        {
                            label: 'Placements',
                            value: metrics.placements,
                            detail:
                                metrics.closingSoon > 0
                                    ? `${metrics.closingSoon} roles closing soon`
                                    : 'completed placements',
                            tone:
                                metrics.placements > 0 ? 'positive' : metrics.closingSoon > 0 ? 'attention' : 'default',
                        },
                    ]}
                />

                <section className="grid gap-5 xl:grid-cols-[minmax(0,1.7fr)_minmax(280px,0.8fr)]">
                    <Card>
                        <div className="flex flex-col gap-1 border-b border-stone-100 px-5 py-4 sm:flex-row sm:items-center sm:justify-between">
                            <div>
                                <h2 className="text-sm font-semibold text-stone-900">Pipeline activity</h2>
                                <p className="mt-0.5 text-xs text-stone-500">
                                    Candidates entering roles over six weeks
                                </p>
                            </div>
                            <span className="tnum text-xs text-stone-400">{metrics.candidates} all time</span>
                        </div>
                        <CardContent className="pb-3 pt-4">
                            <TrendChart
                                points={points}
                                label="Candidates entering the hiring pipeline in each of the last six weeks"
                            />
                        </CardContent>
                    </Card>

                    <Card>
                        <div className="border-b border-stone-100 px-5 py-4">
                            <h2 className="text-sm font-semibold text-stone-900">Placement pipeline</h2>
                            <p className="mt-0.5 text-xs text-stone-500">Current candidate stage</p>
                        </div>
                        <CardContent>
                            <DistributionChart items={distribution} />
                        </CardContent>
                    </Card>
                </section>

                {openRfqs.length > 0 && (
                    <section aria-labelledby="rfq-heading">
                        <div className="mb-3">
                            <h2 id="rfq-heading" className="text-base font-semibold text-stone-950">
                                Open RFQs
                            </h2>
                            <p className="mt-0.5 text-sm text-stone-500">
                                BuyICT and panel RFQs, soonest closing first. Times are Canberra time.
                            </p>
                        </div>
                        <Card className="overflow-hidden">
                            <ul className="divide-y divide-stone-100">
                                {openRfqs.map((item) => (
                                    <li key={item.id}>
                                        <Link
                                            href={`/dashboard/requests/${item.id}`}
                                            className="flex flex-col gap-2 px-5 py-3 transition-colors hover:bg-stone-50 focus-visible:bg-stone-50 focus-visible:outline-2 focus-visible:outline-inset focus-visible:outline-accent md:flex-row md:items-center md:justify-between"
                                        >
                                            <div className="min-w-0">
                                                <p className="truncate text-sm font-semibold text-stone-900">
                                                    {item.title}
                                                </p>
                                                <p className="mt-0.5 truncate text-xs text-stone-500">
                                                    {item.buyerAgency ?? 'Buyer agency not set'}
                                                </p>
                                            </div>
                                            <div className="flex flex-wrap items-center gap-2">
                                                {item.countdown ? (
                                                    <RfqCountdownBadge countdown={item.countdown} />
                                                ) : (
                                                    <Badge>No closing time set</Badge>
                                                )}
                                                <SlotsUsed used={item.slotsUsed} max={item.maxCandidates} />
                                            </div>
                                        </Link>
                                    </li>
                                ))}
                            </ul>
                        </Card>
                    </section>
                )}

                {courtesy && <CourtesyDashboard courtesy={courtesy} />}

                {showShared && (
                    <section aria-labelledby="shared-heading">
                        <div className="mb-3">
                            <h2 id="shared-heading" className="text-base font-semibold text-stone-950">
                                Shared with me
                            </h2>
                            <p className="mt-0.5 text-sm text-stone-500">
                                Applications a recruiter has shared with you for review.
                            </p>
                        </div>
                        {shared.length === 0 ? (
                            <Card>
                                <CardContent className="flex flex-col items-center gap-3 py-10 text-center">
                                    <span className="flex h-11 w-11 items-center justify-center rounded-full bg-accent-tint text-accent ring-1 ring-accent-tint-border">
                                        <Inbox className="h-5 w-5" aria-hidden />
                                    </span>
                                    <p className="max-w-md text-sm text-stone-500">
                                        Nothing has been shared with you yet. When a recruiter shares an application, it
                                        appears here.
                                    </p>
                                </CardContent>
                            </Card>
                        ) : (
                            <Card className="overflow-hidden">
                                <div className="divide-y divide-stone-100">
                                    {shared.map((row) => {
                                        const variant = statusBadgeVariant(row.status);
                                        return (
                                            <Link
                                                key={row.submissionId}
                                                href={`/dashboard/requests/${row.requestId}/submissions/${row.submissionId}`}
                                                className="group grid gap-3 px-5 py-4 transition-colors duration-150 hover:bg-stone-50 focus-visible:bg-stone-50 focus-visible:outline-2 focus-visible:outline-inset focus-visible:outline-accent md:grid-cols-[minmax(0,1fr)_160px_28px] md:items-center md:gap-4"
                                            >
                                                <div className="flex min-w-0 items-start gap-3 md:items-center">
                                                    <span
                                                        className={`mt-1.5 h-2 w-2 shrink-0 rounded-full md:mt-0 ${DOT[variant] ?? DOT.default}`}
                                                        aria-hidden
                                                    />
                                                    <div className="min-w-0">
                                                        <p className="truncate text-sm font-semibold text-stone-900">
                                                            {row.requestTitle}
                                                        </p>
                                                        <p className="tnum mt-0.5 text-xs text-stone-500">
                                                            Shared {new Date(row.sharedAt).toLocaleDateString('en-AU')}
                                                            {row.purged ? ' · data deleted' : ''}
                                                        </p>
                                                    </div>
                                                </div>
                                                <div>
                                                    <Badge variant={variant}>
                                                        {applicationStatusLabel(row.status)}
                                                    </Badge>
                                                </div>
                                                <ChevronRight
                                                    className="hidden h-4 w-4 text-stone-300 transition-colors group-hover:text-stone-600 md:block"
                                                    aria-hidden
                                                />
                                            </Link>
                                        );
                                    })}
                                </div>
                            </Card>
                        )}
                    </section>
                )}

                <section id="caseload" aria-labelledby="caseload-heading">
                    <div className="mb-3 flex items-end justify-between gap-4">
                        <div>
                            <h2 id="caseload-heading" className="text-base font-semibold text-stone-950">
                                Hiring pipeline
                            </h2>
                            <p className="mt-0.5 text-sm text-stone-500">Roles are ordered by most recently created.</p>
                        </div>
                        {metrics.awaitingAction > 0 && (
                            <span className="hidden items-center gap-1.5 text-xs font-medium text-amber-700 sm:flex">
                                <CircleAlert className="h-3.5 w-3.5" aria-hidden />
                                {metrics.awaitingAction} candidate{metrics.awaitingAction === 1 ? '' : 's'} need action
                            </span>
                        )}
                    </div>

                    {roles.length === 0 ? (
                        <Card>
                            <CardContent className="flex flex-col items-center gap-4 py-14 text-center">
                                <span className="flex h-11 w-11 items-center justify-center rounded-full bg-accent-tint text-accent ring-1 ring-accent-tint-border">
                                    <Inbox className="h-5 w-5" aria-hidden />
                                </span>
                                <div>
                                    <h3 className="font-semibold text-stone-900">No roles in your pipeline</h3>
                                    <p className="mx-auto mt-1 max-w-md text-sm text-stone-500">
                                        Add a role, invite candidates, and manage their progress through placement.
                                    </p>
                                </div>
                                {canCreate && <ButtonLink href="/dashboard/requests/new">Create first role</ButtonLink>}
                            </CardContent>
                        </Card>
                    ) : (
                        <Card className="overflow-hidden">
                            <div className="hidden grid-cols-[minmax(0,1fr)_110px_120px_120px_28px] gap-4 border-b border-stone-200 bg-stone-100/65 px-5 py-2.5 text-[0.68rem] font-semibold uppercase tracking-[0.08em] text-stone-500 md:grid">
                                <span>Role</span>
                                <span>Candidates</span>
                                <span>Closing</span>
                                <span>Status</span>
                                <span className="sr-only">Open</span>
                            </div>
                            <div className="divide-y divide-stone-100">
                                {roles.map((request) => {
                                    const variant = statusBadgeVariant(request.status);
                                    return (
                                        <Link
                                            key={request.id}
                                            href={`/dashboard/requests/${request.id}`}
                                            className="group grid gap-3 px-5 py-4 transition-colors duration-150 hover:bg-stone-50 focus-visible:bg-stone-50 focus-visible:outline-2 focus-visible:outline-inset focus-visible:outline-accent md:grid-cols-[minmax(0,1fr)_110px_120px_120px_28px] md:items-center md:gap-4"
                                        >
                                            <div className="flex min-w-0 items-start gap-3 md:items-center">
                                                <span
                                                    className={`mt-1.5 h-2 w-2 shrink-0 rounded-full md:mt-0 ${DOT[variant] ?? DOT.default}`}
                                                    aria-hidden
                                                />
                                                <div className="min-w-0">
                                                    <p className="truncate text-sm font-semibold text-stone-900">
                                                        {request.title}
                                                    </p>
                                                    <p className="mt-0.5 truncate text-xs text-stone-500">
                                                        {request.received
                                                            ? `${request.received} candidate${request.received === 1 ? '' : 's'} ready for review`
                                                            : request.listed
                                                              ? 'Listed to engaged job seekers'
                                                              : 'Private invitation only'}
                                                    </p>
                                                </div>
                                            </div>
                                            <div className="tnum text-sm text-stone-700">
                                                <span className="mr-1 text-xs text-stone-400 md:hidden">
                                                    Candidates:
                                                </span>
                                                {request.candidates}
                                            </div>
                                            <div className="tnum text-sm text-stone-600">
                                                <span className="mr-1 text-xs text-stone-400 md:hidden">Closing:</span>
                                                {request.expiresAt
                                                    ? new Date(request.expiresAt).toLocaleDateString('en-AU', {
                                                          day: 'numeric',
                                                          month: 'short',
                                                          year:
                                                              new Date(request.expiresAt).getFullYear() !==
                                                              new Date(today).getFullYear()
                                                                  ? 'numeric'
                                                                  : undefined,
                                                      })
                                                    : 'Not set'}
                                            </div>
                                            <div>
                                                <Badge variant={variant}>{request.status.replaceAll('_', ' ')}</Badge>
                                            </div>
                                            <ChevronRight
                                                className="hidden h-4 w-4 text-stone-300 transition-colors group-hover:text-stone-600 md:block"
                                                aria-hidden
                                            />
                                        </Link>
                                    );
                                })}
                            </div>
                            <div className="flex items-center justify-between border-t border-stone-100 bg-stone-50/60 px-5 py-3 text-xs text-stone-500">
                                <span className="tnum">{roles.length} roles</span>
                                {canAudit ? (
                                    <Link
                                        href="/dashboard/audit"
                                        className="inline-flex items-center gap-1 font-medium text-stone-700 hover:text-accent"
                                    >
                                        View activity log
                                        <ArrowUpRight className="h-3.5 w-3.5" aria-hidden />
                                    </Link>
                                ) : (
                                    <span>Access is recorded automatically</span>
                                )}
                            </div>
                        </Card>
                    )}
                </section>
            </div>
        </AppShell>
    );
}
