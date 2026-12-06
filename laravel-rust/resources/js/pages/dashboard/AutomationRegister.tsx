import { CircleAlert, ScrollText } from 'lucide-react';

import { ActionForm } from '@/components/action-form';
import { AppShell, type Shell } from '@/components/app-shell';
import { CopyAgentPrompt } from '@/components/copy-agent-prompt';
import {
    Badge,
    Button,
    Card,
    CardContent,
    CardHeader,
    CardTitle,
    Input,
    Label,
    Select,
    Textarea,
} from '@/components/ui';

type DecisionType = 'solely_automated' | 'substantially_assists' | 'not_significant';

interface RegisterItem {
    id: string | null;
    key: string;
    source: 'recruvault' | 'organisation';
    name: string;
    whatItDoes: string;
    personalInformation: string[];
    decisionType: DecisionType;
    decisionLabel: string;
    decisionReason: string | null;
    humanOversight: string;
    optOut: string;
    enabled: boolean;
}

interface Disclosure {
    version: number;
    registryVersion: string;
    text: string;
    sha256: string;
    generatedAt: string;
}

interface Props {
    shell: Shell;
    orgName: string;
    registryVersion: string;
    items: RegisterItem[];
    disclosures: Disclosure[];
    decisionTypes: { value: DecisionType; label: string }[];
    canManage: boolean;
}

function decisionVariant(type: DecisionType): 'amber' | 'blue' | 'default' {
    if (type === 'solely_automated') return 'amber';
    if (type === 'substantially_assists') return 'blue';
    return 'default';
}

function formatDate(value: string) {
    return new Date(value).toLocaleString('en-AU', { dateStyle: 'medium', timeStyle: 'short' });
}

function EntryFields({ item, decisionTypes }: { item?: RegisterItem; decisionTypes: Props['decisionTypes'] }) {
    const id = (name: string) => `${item?.id ?? 'new'}-${name}`;
    return (
        <div className="grid gap-4 sm:grid-cols-2">
            <div className="sm:col-span-2">
                <Label htmlFor={id('name')}>Tool or process name</Label>
                <Input
                    id={id('name')}
                    name="name"
                    required
                    maxLength={120}
                    defaultValue={item?.name}
                    placeholder="For example, SEEK screening questions"
                />
            </div>
            <div className="sm:col-span-2">
                <Label htmlFor={id('description')}>What it does</Label>
                <Textarea
                    id={id('description')}
                    name="description"
                    required
                    maxLength={2000}
                    defaultValue={item?.whatItDoes}
                />
            </div>
            <div>
                <Label htmlFor={id('pi')}>Kinds of personal information (one per line)</Label>
                <Textarea
                    id={id('pi')}
                    name="personal_information"
                    required
                    defaultValue={item?.personalInformation.join('\n')}
                    placeholder={'Resume content\nAnswers to screening questions'}
                />
            </div>
            <div className="space-y-4">
                <div>
                    <Label htmlFor={id('type')}>Decision type</Label>
                    <Select
                        id={id('type')}
                        name="decision_type"
                        defaultValue={item?.decisionType ?? 'substantially_assists'}
                    >
                        {decisionTypes.map((type) => (
                            <option key={type.value} value={type.value}>
                                {type.label}
                            </option>
                        ))}
                    </Select>
                </div>
                <div>
                    <Label htmlFor={id('reason')}>Reason for this classification</Label>
                    <Textarea
                        id={id('reason')}
                        name="decision_reason"
                        maxLength={2000}
                        defaultValue={item?.decisionReason ?? ''}
                    />
                    <p className="mt-1 text-xs text-stone-500">Required when it is not a significant decision.</p>
                </div>
            </div>
            <div>
                <Label htmlFor={id('oversight')}>Human oversight point</Label>
                <Textarea
                    id={id('oversight')}
                    name="human_oversight"
                    required
                    maxLength={2000}
                    defaultValue={item?.humanOversight}
                />
            </div>
            <div>
                <Label htmlFor={id('optout')}>How to opt out or contest it</Label>
                <Textarea id={id('optout')} name="opt_out" required maxLength={2000} defaultValue={item?.optOut} />
            </div>
            <label className="flex items-center gap-2 text-sm text-stone-700 sm:col-span-2">
                <input type="checkbox" name="enabled" defaultChecked={item?.enabled ?? true} />
                In use at your organisation (included in the disclosure)
            </label>
        </div>
    );
}

function ItemCard({
    item,
    canManage,
    decisionTypes,
}: {
    item: RegisterItem;
    canManage: boolean;
    decisionTypes: Props['decisionTypes'];
}) {
    return (
        <div className="py-4">
            <div className="flex flex-wrap items-center gap-2">
                <h3 className="text-sm font-semibold text-stone-900">{item.name}</h3>
                <Badge variant={decisionVariant(item.decisionType)}>{item.decisionLabel}</Badge>
                <Badge variant={item.enabled ? 'green' : 'default'}>{item.enabled ? 'In use' : 'Not in use'}</Badge>
            </div>
            <p className="mt-1.5 text-sm leading-6 text-stone-600">{item.whatItDoes}</p>
            <dl className="mt-3 grid gap-3 text-xs leading-5 text-stone-600 sm:grid-cols-2">
                <div>
                    <dt className="font-semibold text-stone-700">Personal information used</dt>
                    <dd>{item.personalInformation.join('; ')}</dd>
                </div>
                {item.decisionReason && (
                    <div>
                        <dt className="font-semibold text-stone-700">Why this classification</dt>
                        <dd>{item.decisionReason}</dd>
                    </div>
                )}
                <div>
                    <dt className="font-semibold text-stone-700">Human oversight</dt>
                    <dd>{item.humanOversight}</dd>
                </div>
                <div>
                    <dt className="font-semibold text-stone-700">Opting out or contesting</dt>
                    <dd>{item.optOut}</dd>
                </div>
            </dl>
            {canManage && item.id && (
                <div className="mt-3 flex flex-wrap items-start gap-2">
                    <details className="w-full rounded-md border border-stone-200 p-3">
                        <summary className="cursor-pointer text-xs font-semibold text-stone-700">Edit entry</summary>
                        <ActionForm
                            action={`/dashboard/settings/automation/entries/${item.id}`}
                            method="patch"
                            className="mt-3 space-y-4"
                        >
                            <EntryFields item={item} decisionTypes={decisionTypes} />
                            <Button type="submit" size="sm">
                                Save changes
                            </Button>
                        </ActionForm>
                    </details>
                    <ActionForm
                        action={`/dashboard/settings/automation/entries/${item.id}`}
                        method="delete"
                        confirm={{
                            title: 'Remove this entry?',
                            body: 'It will no longer appear in the register or in new disclosures. Earlier disclosure versions are kept.',
                            confirmLabel: 'Remove entry',
                        }}
                    >
                        <Button type="submit" variant="ghost" size="sm">
                            Remove
                        </Button>
                    </ActionForm>
                </div>
            )}
        </div>
    );
}

export default function AutomationRegister({
    shell,
    orgName,
    registryVersion,
    items,
    disclosures,
    decisionTypes,
    canManage,
}: Props) {
    const system = items.filter((item) => item.source === 'recruvault');
    const own = items.filter((item) => item.source === 'organisation');
    const [latest, ...earlier] = disclosures;

    return (
        <AppShell title="Automated-decision register" shell={shell}>
            <div className="mx-auto max-w-4xl space-y-6">
                <header>
                    <p className="text-sm font-medium text-accent">Privacy Act · APP 1.7</p>
                    <h1 className="mt-1 text-[1.9rem] font-semibold tracking-[-0.035em] text-stone-950">
                        Automated-decision register
                    </h1>
                    <p className="mt-2 max-w-3xl text-sm leading-6 text-stone-500">
                        From 10 December 2026, Australian Privacy Principles 1.7 to 1.9 require your privacy policy to
                        say when computer programs use personal information to make decisions, or do things
                        substantially and directly related to making decisions, that could significantly affect a
                        person&apos;s rights or interests. The policy must list the kinds of personal information used,
                        the decisions made solely by a program, and the decisions where a program substantially assists
                        a person. The OAIC&apos;s guidance names recruitment shortlisting as an example, and it covers
                        simple rules and spreadsheets as well as AI.
                    </p>
                </header>

                <div className="flex items-start gap-3 rounded-lg border border-amber-200 bg-amber-50 p-4">
                    <CircleAlert className="mt-0.5 h-5 w-5 shrink-0 text-amber-700" aria-hidden />
                    <p className="text-sm leading-6 text-amber-900">
                        This register and the wording it generates are a starting point, not legal advice. Check them
                        against your own practices and get advice from a privacy professional or lawyer before you
                        publish. Recruvault cannot see tools you use outside it, so add those below.
                    </p>
                </div>

                <Card>
                    <CardHeader>
                        <div className="flex items-center justify-between gap-3">
                            <CardTitle>Recruvault automation</CardTitle>
                            <span className="text-xs text-stone-400">Register version {registryVersion}</span>
                        </div>
                    </CardHeader>
                    <CardContent className="divide-y divide-stone-100 py-0">
                        {system.map((item) => (
                            <ItemCard key={item.key} item={item} canManage={false} decisionTypes={decisionTypes} />
                        ))}
                    </CardContent>
                </Card>

                <Card>
                    <CardHeader>
                        <CardTitle>Your organisation&apos;s other tools</CardTitle>
                    </CardHeader>
                    <CardContent className="space-y-4">
                        {own.length === 0 ? (
                            <p className="text-sm leading-6 text-stone-500">
                                None recorded. Add job-board screening questions, external CV ranking tools, scoring
                                spreadsheets, or any other automation {orgName} uses in recruitment.
                            </p>
                        ) : (
                            <div className="divide-y divide-stone-100">
                                {own.map((item) => (
                                    <ItemCard
                                        key={item.key}
                                        item={item}
                                        canManage={canManage}
                                        decisionTypes={decisionTypes}
                                    />
                                ))}
                            </div>
                        )}
                        {canManage && (
                            <details className="rounded-md border border-stone-200 p-4">
                                <summary className="cursor-pointer text-sm font-semibold text-stone-800">
                                    Add a tool
                                </summary>
                                <ActionForm
                                    action="/dashboard/settings/automation/entries"
                                    resetOnSuccess
                                    className="mt-4 space-y-4"
                                >
                                    <EntryFields decisionTypes={decisionTypes} />
                                    <Button type="submit">Add to register</Button>
                                </ActionForm>
                            </details>
                        )}
                    </CardContent>
                </Card>

                <Card>
                    <CardHeader>
                        <CardTitle className="flex items-center gap-2">
                            <ScrollText className="h-4 w-4 text-accent" aria-hidden />
                            Privacy policy wording
                        </CardTitle>
                    </CardHeader>
                    <CardContent className="space-y-4">
                        <p className="text-sm leading-6 text-stone-600">
                            Generated from the entries marked in use, grouped as APP 1.8 asks. Each version is kept with
                            its SHA-256 hash and time, so you can show what you published and when. Generate a new
                            version whenever the register changes.
                        </p>
                        {latest ? (
                            <div className="space-y-3">
                                <div className="flex flex-wrap items-center justify-between gap-2">
                                    <p className="text-xs text-stone-500">
                                        Version {latest.version} · generated {formatDate(latest.generatedAt)} · register{' '}
                                        {latest.registryVersion}
                                    </p>
                                    <CopyAgentPrompt
                                        prompt={latest.text}
                                        label="Copy wording"
                                        toastTitle="Copied"
                                        toastMessage="Paste it into your privacy policy."
                                    />
                                </div>
                                <pre className="max-h-96 overflow-auto rounded-md border border-stone-200 bg-stone-50 p-4 text-xs leading-5 whitespace-pre-wrap text-stone-800">
                                    {latest.text}
                                </pre>
                                <p className="tnum break-all text-xs text-stone-400">SHA-256 {latest.sha256}</p>
                            </div>
                        ) : (
                            <p className="text-sm text-stone-500">No wording generated yet.</p>
                        )}
                        {canManage && (
                            <ActionForm action="/dashboard/settings/automation/disclosures">
                                <Button type="submit" variant={latest ? 'secondary' : 'default'}>
                                    {latest ? 'Generate a new version' : 'Generate wording'}
                                </Button>
                            </ActionForm>
                        )}
                        {earlier.length > 0 && (
                            <details className="text-xs text-stone-600">
                                <summary className="cursor-pointer font-semibold">Earlier versions</summary>
                                <ul className="mt-2 space-y-1">
                                    {earlier.map((d) => (
                                        <li key={d.version} className="tnum break-all">
                                            Version {d.version} · {formatDate(d.generatedAt)} · {d.sha256}
                                        </li>
                                    ))}
                                </ul>
                            </details>
                        )}
                    </CardContent>
                </Card>

                <p className="text-xs leading-5 text-stone-500">
                    Every stage change in your pipeline records in the audit trail which team member made the decision,
                    and whether any registered automation contributed to the application.
                </p>
            </div>
        </AppShell>
    );
}
