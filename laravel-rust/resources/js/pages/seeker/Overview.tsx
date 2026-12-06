import { Link } from '@inertiajs/react';
import { ArrowUpRight, CheckCircle2, ChevronRight, CircleAlert, FileClock, LockKeyhole } from 'lucide-react';

import { AppShell, type Shell } from '@/components/app-shell';
import { DecisionNotice, type DecisionNoticeItem } from '@/components/decision-notice';
import { SeekerTalentPoolCard, type SeekerTalentPool } from '@/components/talent-pool';
import { DistributionChart, MetricLedger, TrendChart, type DistributionItem } from '@/components/dashboard-visuals';
import { RepresentationList, type RepresentationGrant } from '@/components/representation';
import { Badge, ButtonLink, Card, CardContent, statusBadgeVariant } from '@/components/ui';
import { applicationStatusLabel } from '@/lib/application-status';

interface Props {
    shell: Shell;
    firstName: string;
    metrics: {
        activeApplications: number;
        applications: number;
        saved: number;
        readiness: number;
        hasResume: boolean;
        careerDocuments: number;
        cleanCareerDocuments: number;
        events: number;
        drafts: number;
        followUps: number;
        missingCredentials: number;
        pendingDocuments: number;
    };
    activity: { start: string; value: number }[];
    distribution: DistributionItem[];
    recent: { id: string; status: string; requestTitle: string; orgName: string; expiresAt: string | null }[];
    representations: RepresentationGrant[];
    decisionNotices: { orgName: string; automation: DecisionNoticeItem[] }[];
    talentPool: SeekerTalentPool;
}

export default function Overview({
    shell,
    firstName,
    metrics,
    activity,
    distribution,
    recent,
    representations,
    decisionNotices,
    talentPool,
}: Props) {
    const points = activity.map((month) => ({
        label: new Date(month.start).toLocaleDateString('en-AU', { month: 'short' }),
        value: month.value,
    }));

    return (
        <AppShell title="Overview" shell={shell}>
            <div className="space-y-8">
                <header className="flex flex-col justify-between gap-4 sm:flex-row sm:items-end">
                    <div>
                        <p className="text-sm font-medium text-accent">Welcome back, {firstName}</p>
                        <h1 className="mt-1 text-[1.9rem] font-semibold tracking-[-0.035em] text-stone-950">
                            Your application dashboard
                        </h1>
                        <p className="mt-1 max-w-2xl text-sm text-stone-500">
                            Track every application and keep your resumes, cover letters, and profile ready.
                        </p>
                    </div>
                    <ButtonLink href="/documents" variant="secondary" className="w-full sm:w-auto">
                        <LockKeyhole className="h-4 w-4" aria-hidden />
                        Manage career documents
                    </ButtonLink>
                </header>

                <MetricLedger
                    items={[
                        {
                            label: 'Active applications',
                            value: metrics.activeApplications,
                            detail: `${metrics.applications} applications total`,
                        },
                        {
                            label: 'Saved roles',
                            value: metrics.saved,
                            detail: 'for later',
                        },
                        {
                            label: 'Profile ready',
                            value: `${metrics.readiness}%`,
                            detail: metrics.hasResume ? 'resume on file' : 'resume needed',
                            tone: metrics.readiness >= 80 ? 'positive' : 'attention',
                        },
                        {
                            label: 'Career documents',
                            value: metrics.cleanCareerDocuments,
                            detail: `${metrics.careerDocuments} uploaded`,
                            tone: metrics.hasResume ? 'positive' : 'attention',
                        },
                    ]}
                />

                <section className="grid gap-5 xl:grid-cols-[minmax(0,1.55fr)_minmax(280px,0.85fr)]">
                    <Card>
                        <div className="flex items-center justify-between gap-4 border-b border-stone-100 px-5 py-4">
                            <div>
                                <h2 className="text-sm font-semibold text-stone-900">Application activity</h2>
                                <p className="mt-0.5 text-xs text-stone-500">
                                    Applications and document sharing over six months
                                </p>
                            </div>
                            <span className="tnum text-xs text-stone-400">{metrics.events} events</span>
                        </div>
                        <CardContent className="pb-3 pt-4">
                            <TrendChart
                                points={points}
                                label="Applications and document sharing events in each of the last six months"
                            />
                        </CardContent>
                    </Card>

                    <Card>
                        <div className="border-b border-stone-100 px-5 py-4">
                            <h2 className="text-sm font-semibold text-stone-900">Application pipeline</h2>
                            <p className="mt-0.5 text-xs text-stone-500">Where your applications stand</p>
                        </div>
                        <CardContent>
                            <DistributionChart items={distribution} />
                        </CardContent>
                    </Card>
                </section>

                <section className="grid gap-5 xl:grid-cols-[minmax(0,1.45fr)_minmax(300px,0.75fr)]">
                    <Card className="overflow-hidden">
                        <div className="flex items-center justify-between gap-4 border-b border-stone-100 px-5 py-4">
                            <div>
                                <h2 className="text-sm font-semibold text-stone-900">Recent applications</h2>
                                <p className="mt-0.5 text-xs text-stone-500">Your latest applications and drafts</p>
                            </div>
                            <Link
                                href="/roles"
                                className="inline-flex items-center gap-1 text-xs font-semibold text-stone-600 hover:text-accent"
                            >
                                All applications
                                <ArrowUpRight className="h-3.5 w-3.5" aria-hidden />
                            </Link>
                        </div>
                        {recent.length === 0 ? (
                            <CardContent className="py-10 text-center">
                                <p className="text-sm font-medium text-stone-800">No applications yet</p>
                                <p className="mx-auto mt-1 max-w-md text-sm text-stone-500">
                                    Applications appear here after you start or submit for a role.
                                </p>
                            </CardContent>
                        ) : (
                            <div className="divide-y divide-stone-100">
                                {recent.map((row) => (
                                    <div
                                        key={row.id}
                                        className="grid gap-3 px-5 py-4 sm:grid-cols-[minmax(0,1fr)_auto] sm:items-center"
                                    >
                                        <div className="min-w-0">
                                            <p className="truncate text-sm font-semibold text-stone-900">
                                                {row.requestTitle}
                                            </p>
                                            <p className="mt-0.5 text-xs text-stone-500">
                                                {row.orgName}
                                                {row.expiresAt &&
                                                    ` · closes ${new Date(row.expiresAt).toLocaleDateString('en-AU', {
                                                        day: 'numeric',
                                                        month: 'short',
                                                    })}`}
                                            </p>
                                        </div>
                                        <div className="flex items-center gap-3">
                                            <Badge variant={statusBadgeVariant(row.status)}>
                                                {applicationStatusLabel(row.status)}
                                            </Badge>
                                            <ChevronRight className="h-4 w-4 text-stone-300" aria-hidden />
                                        </div>
                                    </div>
                                ))}
                            </div>
                        )}
                    </Card>

                    <Card>
                        <div className="border-b border-stone-100 px-5 py-4">
                            <h2 className="text-sm font-semibold text-stone-900">Next actions</h2>
                            <p className="mt-0.5 text-xs text-stone-500">Keep your applications moving</p>
                        </div>
                        <CardContent className="p-0">
                            <ul className="divide-y divide-stone-100">
                                {metrics.drafts > 0 && (
                                    <li className="flex gap-3 px-5 py-4">
                                        <FileClock className="mt-0.5 h-4 w-4 shrink-0 text-amber-600" aria-hidden />
                                        <div>
                                            <p className="text-sm font-medium text-stone-800">
                                                Finish {metrics.drafts} draft{metrics.drafts === 1 ? '' : 's'}
                                            </p>
                                            <p className="mt-0.5 text-xs leading-5 text-stone-500">
                                                Reopen the secure link before it expires.
                                            </p>
                                        </div>
                                    </li>
                                )}
                                {metrics.followUps > 0 && (
                                    <li className="flex gap-3 px-5 py-4">
                                        <CircleAlert className="mt-0.5 h-4 w-4 shrink-0 text-amber-700" aria-hidden />
                                        <div>
                                            <p className="text-sm font-medium text-stone-800">
                                                {metrics.followUps} follow-up{metrics.followUps === 1 ? '' : 's'}{' '}
                                                requested
                                            </p>
                                            <p className="mt-0.5 text-xs leading-5 text-stone-500">
                                                Check your email for the recruiter&apos;s request.
                                            </p>
                                        </div>
                                    </li>
                                )}
                                {(metrics.missingCredentials > 0 || !metrics.hasResume) && (
                                    <li className="flex gap-3 px-5 py-4">
                                        <LockKeyhole className="mt-0.5 h-4 w-4 shrink-0 text-stone-500" aria-hidden />
                                        <div>
                                            <p className="text-sm font-medium text-stone-800">
                                                Complete your profile and documents
                                            </p>
                                            <p className="mt-0.5 text-xs leading-5 text-stone-500">
                                                Add a current resume and reusable details to make future applications
                                                faster.
                                            </p>
                                            <Link
                                                href="/documents"
                                                className="mt-2 inline-block text-xs font-semibold text-accent hover:underline"
                                            >
                                                Review career documents
                                            </Link>
                                        </div>
                                    </li>
                                )}
                                {metrics.pendingDocuments > 0 && (
                                    <li className="flex gap-3 px-5 py-4">
                                        <FileClock className="mt-0.5 h-4 w-4 shrink-0 text-sky-600" aria-hidden />
                                        <div>
                                            <p className="text-sm font-medium text-stone-800">
                                                {metrics.pendingDocuments} document
                                                {metrics.pendingDocuments === 1 ? '' : 's'} scanning
                                            </p>
                                            <p className="mt-0.5 text-xs leading-5 text-stone-500">
                                                They will be available after security checks.
                                            </p>
                                        </div>
                                    </li>
                                )}
                                {metrics.drafts === 0 &&
                                    metrics.followUps === 0 &&
                                    metrics.missingCredentials === 0 &&
                                    metrics.hasResume &&
                                    metrics.pendingDocuments === 0 && (
                                        <li className="flex gap-3 px-5 py-6">
                                            <CheckCircle2
                                                className="mt-0.5 h-4 w-4 shrink-0 text-emerald-600"
                                                aria-hidden
                                            />
                                            <div>
                                                <p className="text-sm font-medium text-stone-800">
                                                    You&apos;re up to date
                                                </p>
                                                <p className="mt-0.5 text-xs leading-5 text-stone-500">
                                                    No action is needed right now.
                                                </p>
                                            </div>
                                        </li>
                                    )}
                            </ul>
                        </CardContent>
                    </Card>
                </section>

                <Card>
                    <CardContent>
                        <RepresentationList grants={representations} />
                    </CardContent>
                </Card>
                {decisionNotices.length > 0 && (
                    <section aria-labelledby="decisions-heading">
                        <Card>
                            <div className="border-b border-stone-100 px-5 py-4">
                                <h2 id="decisions-heading" className="text-sm font-semibold text-stone-900">
                                    How decisions are made
                                </h2>
                                <p className="mt-0.5 text-xs text-stone-500">
                                    A person makes every shortlisting decision. Automation each organisation you applied
                                    to has switched on is listed below.
                                </p>
                            </div>
                            <CardContent className="space-y-3">
                                {decisionNotices.map((notice) => (
                                    <div key={notice.orgName}>
                                        <p className="mb-1.5 text-xs font-semibold text-stone-700">{notice.orgName}</p>
                                        <DecisionNotice orgName={notice.orgName} automation={notice.automation} />
                                    </div>
                                ))}
                            </CardContent>
                        </Card>
                    </section>
                )}
                {(talentPool.optIns.length > 0 || talentPool.eligible.length > 0) && (
                    <SeekerTalentPoolCard pool={talentPool} />
                )}
            </div>
        </AppShell>
    );
}
