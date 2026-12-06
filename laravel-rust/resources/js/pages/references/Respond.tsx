import { Form, Head } from '@inertiajs/react';

import { ActionForm } from '@/components/action-form';
import { Button, Card, CardContent, CardHeader, CardTitle, Input, Label, Textarea } from '@/components/ui';

interface Question {
    key: string;
    label: string;
    kind: 'short_text' | 'long_text' | 'yes_no';
    required: boolean;
}

interface Props {
    token: string;
    orgName: string;
    roleTitle: string;
    candidateName: string;
    relationship: string;
    retentionDays: number;
    questions: Question[];
}

const YES_NO = [
    ['yes', 'Yes'],
    ['no', 'No'],
    ['unsure', 'Prefer not to say'],
] as const;

export default function Respond({
    token,
    orgName,
    roleTitle,
    candidateName,
    relationship,
    retentionDays,
    questions,
}: Props) {
    return (
        <main className="mx-auto max-w-2xl space-y-6 p-4 py-8">
            <Head title={`Reference for ${candidateName}`} />
            <div>
                <p className="text-sm text-stone-500">{orgName} requests via Recruvault</p>
                <h1 className="text-2xl font-bold">Reference for {candidateName}</h1>
                <p className="mt-1 text-sm text-stone-600">
                    {roleTitle} · nominated as: {relationship}
                </p>
            </div>

            <Card>
                <CardHeader>
                    <CardTitle>Privacy notice</CardTitle>
                </CardHeader>
                <CardContent className="space-y-2 text-sm text-stone-700">
                    <p>
                        {candidateName} nominated you and consented to {orgName} contacting you about this application
                        only. Your email address and phone number are never shown to {orgName} and are not used for any
                        other purpose.
                    </p>
                    <p className="text-xs text-stone-500">
                        Your answers are encrypted, readable only by authorised staff at {orgName}, every access is
                        logged, and they are deleted with the application under {orgName}&apos;s retention policy (about{' '}
                        {retentionDays} days). You can decline instead of answering.
                    </p>
                </CardContent>
            </Card>

            <Form action={`/ref/${token}/respond`} method="post" className="space-y-6">
                {({ processing }) => (
                    <Card>
                        <CardHeader>
                            <CardTitle>Questions</CardTitle>
                        </CardHeader>
                        <CardContent className="space-y-5">
                            {questions.map((q) => {
                                const id = `q_${q.key}`;
                                const name = `answers[${q.key}]`;
                                return (
                                    <div key={q.key}>
                                        {q.kind === 'yes_no' ? (
                                            <fieldset>
                                                <legend className="mb-1.5 text-sm font-medium text-stone-700">
                                                    {q.label}
                                                    {q.required && <span className="text-red-600"> *</span>}
                                                </legend>
                                                <div className="flex flex-wrap gap-4 text-sm">
                                                    {YES_NO.map(([value, label]) => (
                                                        <label key={value} className="flex items-center gap-2">
                                                            <input
                                                                type="radio"
                                                                name={name}
                                                                value={value}
                                                                required={q.required}
                                                            />
                                                            {label}
                                                        </label>
                                                    ))}
                                                </div>
                                            </fieldset>
                                        ) : (
                                            <>
                                                <Label htmlFor={id}>
                                                    {q.label}
                                                    {q.required && <span className="text-red-600"> *</span>}
                                                </Label>
                                                {q.kind === 'long_text' ? (
                                                    <Textarea
                                                        id={id}
                                                        name={name}
                                                        required={q.required}
                                                        maxLength={5000}
                                                    />
                                                ) : (
                                                    <Input id={id} name={name} required={q.required} maxLength={5000} />
                                                )}
                                            </>
                                        )}
                                    </div>
                                );
                            })}
                            <Button type="submit" size="lg" className="w-full" disabled={processing}>
                                {processing ? 'Submitting…' : 'Submit reference'}
                            </Button>
                            <p className="text-center text-xs text-stone-500">
                                Submitting closes this link. You can&apos;t edit answers afterwards.
                            </p>
                        </CardContent>
                    </Card>
                )}
            </Form>

            <ActionForm
                action={`/ref/${token}/decline`}
                confirm={{
                    title: 'Decline this reference request?',
                    body: `${orgName} will see that you declined. You won't be contacted again about this request.`,
                    confirmLabel: 'Decline request',
                }}
                className="text-center"
            >
                <Button type="submit" variant="ghost">
                    I&apos;d rather not give a reference
                </Button>
            </ActionForm>
        </main>
    );
}
