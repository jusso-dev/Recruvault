import { Form } from '@inertiajs/react';
import { useState } from 'react';

import { FieldError } from '@/components/field-error';
import { Button, Label, Textarea } from '@/components/ui';
import { LinkShell } from '@/layouts/link-shell';

interface Day {
    date: string;
    label: string;
    quantity: string;
    note: string | null;
}

interface Props {
    token: string;
    timesheet: {
        orgName: string;
        contractorFirstName: string;
        roleTitle: string;
        period: string;
        unit: 'hours' | 'days';
        days: Day[];
        total: string;
        expiresAt: string;
    };
}

export default function Approve({ token, timesheet }: Props) {
    const [querying, setQuerying] = useState(false);
    const expires = new Date(timesheet.expiresAt).toLocaleDateString('en-AU', {
        day: 'numeric',
        month: 'long',
        year: 'numeric',
    });

    return (
        <LinkShell title="Approve timesheet">
            <p className="text-sm font-medium text-accent">Timesheet from {timesheet.orgName}</p>
            <h1 className="mt-1 text-lg font-semibold">
                {timesheet.contractorFirstName} · {timesheet.roleTitle}
            </h1>
            <p className="mt-1 text-sm text-stone-600">{timesheet.period}</p>

            <table className="mt-4 w-full text-sm">
                <caption className="sr-only">Daily breakdown</caption>
                <thead>
                    <tr className="border-b border-stone-200 text-left text-xs text-stone-500">
                        <th scope="col" className="py-2 font-medium">
                            Day
                        </th>
                        <th scope="col" className="py-2 text-right font-medium">
                            Recorded
                        </th>
                    </tr>
                </thead>
                <tbody>
                    {timesheet.days.map((day) => (
                        <tr key={day.date} className="border-b border-stone-100 align-top">
                            <th scope="row" className="py-2 font-normal text-stone-700">
                                {day.label}
                                {day.note && <span className="mt-0.5 block text-xs text-stone-500">{day.note}</span>}
                            </th>
                            <td className="tnum py-2 text-right text-stone-900">{day.quantity}</td>
                        </tr>
                    ))}
                </tbody>
                <tfoot>
                    <tr>
                        <th scope="row" className="pt-3 text-left font-semibold">
                            Total
                        </th>
                        <td className="tnum pt-3 text-right font-semibold">{timesheet.total}</td>
                    </tr>
                </tfoot>
            </table>

            <Form action={`/t/${token}`} method="post" className="mt-5 space-y-3">
                {({ errors, processing }) => (
                    <>
                        {querying ? (
                            <>
                                <input type="hidden" name="decision" value="query" />
                                <div>
                                    <Label htmlFor="comment">What needs to change?</Label>
                                    <Textarea id="comment" name="comment" required maxLength={2000} autoFocus />
                                    <FieldError message={errors.comment} />
                                </div>
                                <div className="flex gap-2">
                                    <Button type="submit" disabled={processing} className="flex-1">
                                        Send query
                                    </Button>
                                    <Button type="button" variant="secondary" onClick={() => setQuerying(false)}>
                                        Cancel
                                    </Button>
                                </div>
                            </>
                        ) : (
                            <div className="flex gap-2">
                                <Button
                                    type="submit"
                                    name="decision"
                                    value="approve"
                                    variant="accent"
                                    disabled={processing}
                                    className="flex-1"
                                >
                                    Approve {timesheet.total}
                                </Button>
                                <Button type="button" variant="secondary" onClick={() => setQuerying(true)}>
                                    Query
                                </Button>
                            </div>
                        )}
                    </>
                )}
            </Form>

            <p className="mt-4 text-xs leading-5 text-stone-500">
                This link works for one decision and expires on {expires}. You don&apos;t need an account. If you are
                not the right approver, contact {timesheet.orgName} rather than forwarding the link.
            </p>
        </LinkShell>
    );
}
