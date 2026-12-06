import { ActionForm } from '@/components/action-form';
import { AppShell, type Shell } from '@/components/app-shell';
import { Badge, Button, Card, CardContent, CardHeader, CardTitle, Input, Label, Textarea } from '@/components/ui';

interface Props {
    shell: Shell;
    answers: { id: string; title: string; tags: string[]; createdAt: string }[];
}

export default function RfqAnswers({ shell, answers }: Props) {
    return (
        <AppShell title="Answer library" shell={shell}>
            <div className="mx-auto max-w-3xl space-y-6">
                <div>
                    <h1 className="text-2xl font-bold">Answer library</h1>
                    <p className="mt-1 text-sm text-stone-500">
                        Saved selection-criteria answers your team can draw on. Tag each answer with the criterion
                        keywords it fits, like &ldquo;stakeholder engagement&rdquo; or &ldquo;agile&rdquo;. The response
                        editor suggests matching answers; it never fills them in.
                    </p>
                </div>

                <Card>
                    <CardHeader>
                        <CardTitle>Add an answer</CardTitle>
                    </CardHeader>
                    <CardContent>
                        <ActionForm action="/dashboard/rfq-answers" resetOnSuccess className="space-y-3">
                            <div>
                                <Label htmlFor="answerTitle">Title</Label>
                                <Input id="answerTitle" name="title" required maxLength={200} />
                            </div>
                            <div>
                                <Label htmlFor="answerTags">Keywords (comma separated)</Label>
                                <Input id="answerTags" name="tags" placeholder="stakeholder engagement, agile" />
                            </div>
                            <div>
                                <Label htmlFor="answerBody">Answer</Label>
                                <Textarea id="answerBody" name="body" rows={6} required />
                            </div>
                            <Button type="submit">Save answer</Button>
                        </ActionForm>
                    </CardContent>
                </Card>

                <Card>
                    <CardHeader>
                        <CardTitle>Saved answers</CardTitle>
                    </CardHeader>
                    <CardContent>
                        {answers.length === 0 ? (
                            <p className="text-sm text-stone-500">No saved answers yet.</p>
                        ) : (
                            <ul className="divide-y divide-stone-100">
                                {answers.map((answer) => (
                                    <li key={answer.id} className="flex items-center justify-between gap-3 py-2">
                                        <div className="min-w-0">
                                            <p className="truncate text-sm font-medium">{answer.title}</p>
                                            <div className="mt-1 flex flex-wrap gap-1">
                                                {answer.tags.map((tag) => (
                                                    <Badge key={tag}>{tag}</Badge>
                                                ))}
                                            </div>
                                        </div>
                                        <ActionForm
                                            action={`/dashboard/rfq-answers/${answer.id}`}
                                            method="delete"
                                            confirm={{
                                                title: 'Delete this answer?',
                                                body: `"${answer.title}" is removed from the library and cannot be restored.`,
                                                confirmLabel: 'Delete answer',
                                            }}
                                        >
                                            <Button type="submit" variant="ghost" size="sm">
                                                Delete
                                            </Button>
                                        </ActionForm>
                                    </li>
                                ))}
                            </ul>
                        )}
                    </CardContent>
                </Card>
            </div>
        </AppShell>
    );
}
