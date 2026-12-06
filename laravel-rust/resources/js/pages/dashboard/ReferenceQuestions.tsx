import { router } from '@inertiajs/react';
import { useState } from 'react';

import { ActionForm } from '@/components/action-form';
import { AppShell, type Shell } from '@/components/app-shell';
import { Button, Card, CardContent, CardHeader, CardTitle, Input, Label, Select } from '@/components/ui';

type Kind = 'short_text' | 'long_text' | 'yes_no';

interface Question {
    key?: string;
    label: string;
    kind: Kind;
    required: boolean;
}

interface Props {
    shell: Shell;
    questions: Question[];
}

const KINDS: [Kind, string][] = [
    ['short_text', 'Short answer'],
    ['long_text', 'Paragraph'],
    ['yes_no', 'Yes / no'],
];

const MAX_QUESTIONS = 15;

export default function ReferenceQuestions({ shell, questions: initial }: Props) {
    const [questions, setQuestions] = useState<Question[]>(initial);
    const [saving, setSaving] = useState(false);

    function update(index: number, change: Partial<Question>) {
        setQuestions((list) => list.map((q, i) => (i === index ? { ...q, ...change } : q)));
    }

    function move(index: number, by: number) {
        setQuestions((list) => {
            const next = [...list];
            const [item] = next.splice(index, 1);
            next.splice(index + by, 0, item);
            return next;
        });
    }

    function save(event: React.FormEvent) {
        event.preventDefault();
        setSaving(true);
        router.put(
            '/dashboard/settings/reference-questions',
            { questions: questions.map(({ label, kind, required }) => ({ label, kind, required })) },
            { preserveScroll: true, onFinish: () => setSaving(false) },
        );
    }

    return (
        <AppShell title="Reference check questions" shell={shell}>
            <div className="mx-auto max-w-3xl space-y-6">
                <div>
                    <h1 className="text-2xl font-bold">Reference check questions</h1>
                    <p className="mt-1 text-sm text-stone-500">
                        Referees answer these through their secure link. Changes apply to new referee requests; referees
                        already contacted keep the questions they were sent.
                    </p>
                </div>

                <Card>
                    <CardHeader>
                        <CardTitle>Questions</CardTitle>
                    </CardHeader>
                    <CardContent>
                        <form onSubmit={save} className="space-y-4">
                            <ol className="space-y-3">
                                {questions.map((q, index) => (
                                    <li
                                        key={index}
                                        className="grid gap-3 rounded-md border border-stone-200 p-3 sm:grid-cols-[minmax(0,1fr)_10rem]"
                                    >
                                        <div>
                                            <Label htmlFor={`label-${index}`}>Question {index + 1}</Label>
                                            <Input
                                                id={`label-${index}`}
                                                value={q.label}
                                                maxLength={300}
                                                required
                                                onChange={(e) => update(index, { label: e.target.value })}
                                            />
                                        </div>
                                        <div>
                                            <Label htmlFor={`kind-${index}`}>Answer type</Label>
                                            <Select
                                                id={`kind-${index}`}
                                                value={q.kind}
                                                onChange={(e) => update(index, { kind: e.target.value as Kind })}
                                            >
                                                {KINDS.map(([value, label]) => (
                                                    <option key={value} value={value}>
                                                        {label}
                                                    </option>
                                                ))}
                                            </Select>
                                        </div>
                                        <div className="flex flex-wrap items-center gap-3 sm:col-span-2">
                                            <label className="flex items-center gap-2 text-sm">
                                                <input
                                                    type="checkbox"
                                                    checked={q.required}
                                                    onChange={(e) => update(index, { required: e.target.checked })}
                                                />
                                                Required
                                            </label>
                                            <Button
                                                type="button"
                                                variant="ghost"
                                                size="sm"
                                                disabled={index === 0}
                                                onClick={() => move(index, -1)}
                                                aria-label={`Move question ${index + 1} up`}
                                            >
                                                Up
                                            </Button>
                                            <Button
                                                type="button"
                                                variant="ghost"
                                                size="sm"
                                                disabled={index === questions.length - 1}
                                                onClick={() => move(index, 1)}
                                                aria-label={`Move question ${index + 1} down`}
                                            >
                                                Down
                                            </Button>
                                            <Button
                                                type="button"
                                                variant="ghost"
                                                size="sm"
                                                disabled={questions.length === 1}
                                                onClick={() =>
                                                    setQuestions((list) => list.filter((_, i) => i !== index))
                                                }
                                                aria-label={`Remove question ${index + 1}`}
                                            >
                                                Remove
                                            </Button>
                                        </div>
                                    </li>
                                ))}
                            </ol>
                            <div className="flex flex-wrap gap-2">
                                <Button
                                    type="button"
                                    variant="secondary"
                                    disabled={questions.length >= MAX_QUESTIONS}
                                    onClick={() =>
                                        setQuestions((list) => [
                                            ...list,
                                            { label: '', kind: 'long_text', required: false },
                                        ])
                                    }
                                >
                                    Add question
                                </Button>
                                <Button type="submit" disabled={saving}>
                                    {saving ? 'Saving…' : 'Save questions'}
                                </Button>
                            </div>
                        </form>
                    </CardContent>
                </Card>

                <ActionForm
                    action="/dashboard/settings/reference-questions"
                    method="delete"
                    confirm={{
                        title: 'Reset to the default questions?',
                        body: 'Your custom questions are replaced with the Recruvault default questionnaire for new referee requests.',
                        confirmLabel: 'Reset questions',
                    }}
                >
                    <Button type="submit" variant="ghost">
                        Reset to default questions
                    </Button>
                </ActionForm>
            </div>
        </AppShell>
    );
}
