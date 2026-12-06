import { Link } from '@inertiajs/react';
import { CircleAlert, ShieldAlert } from 'lucide-react';

import { Card } from '@/components/ui';
import { formatBasisPoints, formatDate, type PlacementAlerts as Alerts } from '@/lib/placements';

/** Overdue margin step-downs and licence gaps on active placements. Renders nothing when clear. */
export function PlacementAlerts({ alerts }: { alerts: Alerts }) {
    const { overdueSteps, licenceWarnings } = alerts;
    if (overdueSteps.length === 0 && licenceWarnings.length === 0) return null;

    return (
        <section aria-labelledby="placement-alerts-heading">
            <Card className="border-red-200">
                <div className="border-b border-red-100 bg-red-50 px-5 py-3">
                    <h2
                        id="placement-alerts-heading"
                        className="flex items-center gap-2 text-sm font-semibold text-red-900"
                    >
                        <CircleAlert className="h-4 w-4" aria-hidden />
                        Placement compliance needs attention
                    </h2>
                </div>
                <ul className="divide-y divide-stone-100">
                    {overdueSteps.map((step) => (
                        <li key={step.stepId}>
                            <Link
                                href={`/dashboard/placements/${step.placementId}`}
                                className="flex flex-col gap-1 px-5 py-3 text-sm hover:bg-stone-50 focus-visible:outline-2 focus-visible:outline-inset focus-visible:outline-accent sm:flex-row sm:items-center sm:justify-between"
                            >
                                <span>
                                    <span className="font-semibold text-red-800">Margin step overdue:</span>{' '}
                                    {step.roleTitle}
                                    {step.candidate ? ` · ${step.candidate}` : ''}
                                </span>
                                <span className="tnum text-xs text-stone-600">
                                    {formatBasisPoints(step.marginBasisPoints)} from {formatDate(step.effectiveOn)}, not
                                    confirmed
                                </span>
                            </Link>
                        </li>
                    ))}
                    {licenceWarnings.map((warning) => (
                        <li key={`${warning.placementId}-${warning.state}`}>
                            <Link
                                href={`/dashboard/placements/${warning.placementId}`}
                                className="flex flex-col gap-1 px-5 py-3 text-sm hover:bg-stone-50 focus-visible:outline-2 focus-visible:outline-inset focus-visible:outline-accent sm:flex-row sm:items-center sm:justify-between"
                            >
                                <span className="flex items-center gap-2">
                                    <ShieldAlert className="h-4 w-4 text-red-700" aria-hidden />
                                    <span>
                                        <span className="font-semibold text-red-800">
                                            {warning.state.toUpperCase()} labour hire licence{' '}
                                            {warning.problem === 'expired' ? 'expired' : 'missing'}:
                                        </span>{' '}
                                        {warning.roleTitle}
                                        {warning.candidate ? ` · ${warning.candidate}` : ''}
                                    </span>
                                </span>
                                <span className="text-xs text-stone-600">Update the licence register</span>
                            </Link>
                        </li>
                    ))}
                </ul>
            </Card>
        </section>
    );
}
