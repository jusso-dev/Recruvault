import { Form } from '@inertiajs/react';
import { ShieldCheck } from 'lucide-react';

import { ActionForm } from '@/components/action-form';
import { AppShell, type Shell } from '@/components/app-shell';
import { FieldError } from '@/components/field-error';
import { Badge, Button, Card, CardContent, CardHeader, CardTitle, Input, Label } from '@/components/ui';
import { REFEREE_STATUS_LABELS, refereeStatusVariant, type RefereeStatus } from '@/lib/references';

interface Referee {
    id: string;
    name: string;
    relationship: string;
    organisation: string;
    status: RefereeStatus;
    nominatedAt: string;
    canWithdraw: boolean;
}

interface Props {
    shell: Shell;
    noticeVersion: string;
    application: {
        submissionId: string;
        roleTitle: string;
        orgName: string;
        active: boolean;
        maxReferees: number;
        referees: Referee[];
    };
}

export default function Referees({ shell, noticeVersion, application }: Props) {
    const { submissionId, roleTitle, orgName, active, maxReferees, referees } = application;
    const current = referees.filter((r) => r.status !== 'withdrawn');
    const canNominate = active && current.length < maxReferees;

    return (
        <AppShell title={`Referees: ${roleTitle}`} shell={shell}>
            <div className="max-w-4xl space-y-8">
                <header>
                    <p className="text-sm font-medium text-accent">Reference check</p>
                    <h1 className="mt-1 text-[1.9rem] font-semibold tracking-[-0.035em] text-stone-950">
                        Referees for {roleTitle}
                    </h1>
                    <p className="mt-2 max-w-3xl text-sm leading-6 text-stone-500">
                        {orgName} has asked for referees for this application. You decide who to nominate, and you can
                        withdraw a referee any time before they respond.
                    </p>
                </header>

                <section
                    aria-labelledby="privacy-heading"
                    className="flex gap-3 rounded-lg border border-emerald-200 bg-emerald-50 p-4 text-sm text-emerald-950"
                >
                    <ShieldCheck className="mt-0.5 h-5 w-5 shrink-0" aria-hidden />
                    <div className="space-y-1">
                        <h2 id="privacy-heading" className="font-semibold">
                            Your referees&apos; contact details stay private
                        </h2>
                        <p>
                            {orgName} sees each referee&apos;s name, organisation and relationship to you, never their
                            email or phone number. Recruvault uses those details only to send the secure reference link
                            and up to two reminders. There is no export or API that gives them to {orgName}, so your
                            referees can&apos;t be added to a sales list.
                        </p>
                    </div>
                </section>

                <Card>
                    <CardHeader>
                        <div className="flex items-center justify-between gap-3">
                            <CardTitle>Nominated referees</CardTitle>
                            <Badge>
                                {current.length} of {maxReferees}
                            </Badge>
                        </div>
                    </CardHeader>
                    <CardContent>
                        {referees.length === 0 ? (
                            <p className="text-sm text-stone-500">You haven&apos;t nominated anyone yet.</p>
                        ) : (
                            <ul className="divide-y divide-stone-100">
                                {referees.map((referee) => (
                                    <li
                                        key={referee.id}
                                        className="flex flex-col justify-between gap-2 py-3 text-sm sm:flex-row sm:items-center"
                                    >
                                        <div className="min-w-0">
                                            <p className="font-medium text-stone-900">{referee.name}</p>
                                            <p className="text-stone-500">
                                                {referee.relationship} · {referee.organisation}
                                            </p>
                                        </div>
                                        <div className="flex items-center gap-2">
                                            <Badge variant={refereeStatusVariant(referee.status)}>
                                                {REFEREE_STATUS_LABELS[referee.status]}
                                            </Badge>
                                            {referee.canWithdraw && (
                                                <ActionForm
                                                    action={`/referees/${referee.id}`}
                                                    method="delete"
                                                    confirm={{
                                                        title: `Withdraw ${referee.name}?`,
                                                        body: 'Their secure link stops working straight away and their contact details are destroyed.',
                                                        confirmLabel: 'Withdraw referee',
                                                    }}
                                                >
                                                    <Button type="submit" variant="ghost" size="sm">
                                                        Withdraw
                                                    </Button>
                                                </ActionForm>
                                            )}
                                        </div>
                                    </li>
                                ))}
                            </ul>
                        )}
                    </CardContent>
                </Card>

                {canNominate ? (
                    <Card>
                        <CardHeader>
                            <CardTitle>Nominate a referee</CardTitle>
                        </CardHeader>
                        <CardContent>
                            <Form
                                action={`/applications/${submissionId}/referees`}
                                method="post"
                                resetOnSuccess
                                options={{ preserveScroll: true }}
                                className="grid gap-4 sm:grid-cols-2"
                            >
                                {({ errors, processing }) => (
                                    <>
                                        <div>
                                            <Label htmlFor="name">Full name</Label>
                                            <Input id="name" name="name" required maxLength={120} autoComplete="off" />
                                            <FieldError message={errors.name} />
                                        </div>
                                        <div>
                                            <Label htmlFor="relationship">Relationship to you</Label>
                                            <Input
                                                id="relationship"
                                                name="relationship"
                                                required
                                                maxLength={120}
                                                placeholder="Former manager"
                                            />
                                            <FieldError message={errors.relationship} />
                                        </div>
                                        <div>
                                            <Label htmlFor="organisation">Organisation</Label>
                                            <Input
                                                id="organisation"
                                                name="organisation"
                                                required
                                                maxLength={160}
                                                placeholder="Where you worked together"
                                            />
                                            <FieldError message={errors.organisation} />
                                        </div>
                                        <div>
                                            <Label htmlFor="email">Email (private)</Label>
                                            <Input
                                                id="email"
                                                name="email"
                                                type="email"
                                                required
                                                maxLength={254}
                                                autoComplete="off"
                                            />
                                            <FieldError message={errors.email} />
                                        </div>
                                        <div>
                                            <Label htmlFor="phone">Phone (optional, private)</Label>
                                            <Input
                                                id="phone"
                                                name="phone"
                                                type="tel"
                                                maxLength={32}
                                                autoComplete="off"
                                            />
                                            <FieldError message={errors.phone} />
                                        </div>
                                        <div className="sm:col-span-2">
                                            <label className="flex items-start gap-2 text-sm text-stone-700">
                                                <input
                                                    type="checkbox"
                                                    name="consent"
                                                    value="yes"
                                                    required
                                                    className="mt-0.5"
                                                />
                                                <span>
                                                    I have this person&apos;s agreement to be a referee. Recruvault will
                                                    contact this person only about this application.
                                                </span>
                                            </label>
                                            <FieldError message={errors.consent} />
                                            <p className="mt-1 text-xs text-stone-500">
                                                Consent notice {noticeVersion}. Your consent is recorded in your consent
                                                ledger for this application.
                                            </p>
                                        </div>
                                        <div className="sm:col-span-2">
                                            <Button type="submit" disabled={processing}>
                                                {processing ? 'Nominating…' : 'Nominate and send secure link'}
                                            </Button>
                                        </div>
                                    </>
                                )}
                            </Form>
                        </CardContent>
                    </Card>
                ) : (
                    <p className="text-sm text-stone-500">
                        {active
                            ? `You've nominated the maximum of ${maxReferees} referees. Withdraw one to nominate someone else.`
                            : 'This application is no longer active, so you can’t nominate new referees.'}
                    </p>
                )}
            </div>
        </AppShell>
    );
}
