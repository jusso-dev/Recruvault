import type { FormComponentRef } from '@inertiajs/core';
import { Form, Head, router } from '@inertiajs/react';
import { useRef } from 'react';

import { DecisionNotice, type DecisionNoticeItem } from '@/components/decision-notice';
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

interface Field {
    id: string;
    key: string;
    type: string;
    label: string;
    helpText: string | null;
    required: boolean;
    sensitive: boolean;
}

interface Props {
    token: string;
    orgName: string;
    decisionNotice: { automation: DecisionNoticeItem[] };
    retentionDays: number;
    role: {
        title: string;
        description: string | null;
        consentPurpose: string | null;
        consentNoticeVersion: string;
        jdViewMode: 'view_only' | 'allow_download';
        ndaDocumentId: string | null;
    };
    fields: Field[];
    options: Record<string, { code: string; label: string }[]>;
    prefill: Record<string, { value: string; walletItemId: string }>;
    draft: Record<string, string>;
    draftLost: boolean;
    jdDocumentId: string | null;
    ndaViewable: boolean;
    watermark: string;
    representation: {
        noticeVersion: string;
        notice: string;
        opportunityRef: string | null;
        duplicate: boolean;
    } | null;
}

const DOCUMENT_ACCEPT =
    '.pdf,.docx,application/pdf,application/vnd.openxmlformats-officedocument.wordprocessingml.document';

export default function Respond(props: Props) {
    const { token, orgName, role, fields, options, prefill, draft, representation } = props;
    const form = useRef<FormComponentRef>(null);
    const prefilled = Object.keys(prefill).length;
    const hasDraft = Object.keys(draft).length > 0;

    function saveDraft() {
        if (!form.current) return;
        const answers: Record<string, string> = {};
        form.current.getFormData().forEach((value, key) => {
            const match = key.match(/^answers\[(.+)\]$/);
            if (match && typeof value === 'string') answers[match[1]] = value;
        });
        router.post(`/r/${token}/draft`, { answers }, { preserveScroll: true });
    }

    return (
        <main className="mx-auto max-w-2xl space-y-6 p-4 py-8">
            <Head title={role.title} />
            <div>
                <p className="text-sm text-stone-500">{orgName} requests via Recruvault</p>
                <h1 className="text-2xl font-bold">{role.title}</h1>
                {role.description && <p className="mt-2 text-sm text-stone-600">{role.description}</p>}
            </div>

            <Card>
                <CardHeader>
                    <CardTitle>Who is asking, and why</CardTitle>
                </CardHeader>
                <CardContent className="space-y-2 text-sm text-stone-700">
                    <p>
                        <strong>{orgName}</strong> is requesting the information below for this role.
                    </p>
                    {role.consentPurpose && <p>{role.consentPurpose}</p>}
                    <p className="text-xs text-stone-500">
                        Collection notice ({role.consentNoticeVersion}): your data is encrypted, visible only to
                        authorised staff at {orgName}, never sent by email, and automatically deleted{' '}
                        {props.retentionDays} days after submission. Every access is logged. You can request deletion at
                        any time.
                    </p>
                </CardContent>
            </Card>

            {props.jdDocumentId && (
                <Card>
                    <CardHeader>
                        <CardTitle>Job description</CardTitle>
                    </CardHeader>
                    <CardContent>
                        <div className="relative overflow-hidden rounded-lg border border-stone-200">
                            <iframe
                                src={`/documents/${props.jdDocumentId}/view`}
                                className="h-[480px] w-full"
                                title="Job description PDF"
                            />
                            <div
                                aria-hidden
                                className="pointer-events-none absolute inset-0 flex flex-wrap content-around items-center justify-around opacity-20"
                            >
                                {Array.from({ length: 6 }).map((_, i) => (
                                    <span key={i} className="rotate-[-20deg] text-xs font-semibold text-stone-700">
                                        {props.watermark}
                                    </span>
                                ))}
                            </div>
                        </div>
                        {role.jdViewMode === 'allow_download' ? (
                            <a
                                href={`/documents/${props.jdDocumentId}/view?download=1`}
                                className="mt-2 inline-block text-sm underline"
                            >
                                Download PDF
                            </a>
                        ) : (
                            <p className="mt-2 text-xs text-stone-500">
                                View-only: the recruiter has disabled downloading for this document.
                            </p>
                        )}
                    </CardContent>
                </Card>
            )}

            <Form ref={form} action={`/r/${token}/respond`} method="post" className="space-y-6">
                {({ processing }) => (
                    <>
                        <Card>
                            <CardHeader>
                                <CardTitle>Requested information</CardTitle>
                            </CardHeader>
                            <CardContent className="space-y-4">
                                {hasDraft && (
                                    <p className="rounded-lg border border-accent-tint-border bg-accent-tint p-3 text-sm text-accent">
                                        We restored your saved draft. Review your answers, re-attach any files, then
                                        submit.
                                    </p>
                                )}
                                {props.draftLost && (
                                    <p
                                        role="status"
                                        className="rounded-lg border border-amber-200 bg-amber-50 p-3 text-sm text-amber-900"
                                    >
                                        Your saved draft couldn&apos;t be restored in this browser, so it was discarded.
                                        Drafts can only be reopened in the browser that saved them. Please fill in your
                                        answers again.
                                    </p>
                                )}
                                {prefilled > 0 && (
                                    <p className="rounded-lg bg-emerald-50 p-3 text-sm text-emerald-800">
                                        {prefilled} field{prefilled === 1 ? '' : 's'} pre-filled from your wallet.
                                        Review each value before you submit; sharing is recorded in your consent ledger.
                                    </p>
                                )}
                                {fields.map((field) => {
                                    const pre = prefill[field.id];
                                    const id = `field_${field.id}`;
                                    const name =
                                        field.type === 'file_upload' ? `files[${field.id}]` : `answers[${field.id}]`;
                                    // A saved draft answer wins over wallet pre-fill; files never carry over...
                                    const initial = draft[field.id] ?? pre?.value;
                                    return (
                                        <div key={field.id}>
                                            <Label htmlFor={id}>
                                                {field.label}
                                                {field.required && <span className="text-red-600"> *</span>}
                                                {field.sensitive && (
                                                    <Badge variant="amber" className="ml-2">
                                                        encrypted
                                                    </Badge>
                                                )}
                                            </Label>
                                            {field.helpText && (
                                                <p className="mb-1 text-xs text-stone-500">{field.helpText}</p>
                                            )}
                                            {field.type === 'single_select' ? (
                                                <Select
                                                    id={id}
                                                    name={name}
                                                    defaultValue={initial ?? ''}
                                                    required={field.required}
                                                >
                                                    <option value="">Select…</option>
                                                    {(options[field.id] ?? []).map((o) => (
                                                        <option key={o.code} value={o.code}>
                                                            {o.label}
                                                        </option>
                                                    ))}
                                                </Select>
                                            ) : field.type === 'long_text' ? (
                                                <Textarea
                                                    id={id}
                                                    name={name}
                                                    defaultValue={initial}
                                                    required={field.required}
                                                />
                                            ) : field.type === 'boolean' || field.type === 'consent' ? (
                                                <label className="flex items-center gap-2 text-sm">
                                                    <input type="checkbox" id={id} name={name} value="yes" />
                                                    Yes
                                                </label>
                                            ) : field.type === 'file_upload' ? (
                                                <Input
                                                    id={id}
                                                    name={name}
                                                    type="file"
                                                    accept={
                                                        ['resume', 'cover_letter'].includes(field.key)
                                                            ? DOCUMENT_ACCEPT
                                                            : 'application/pdf,image/*'
                                                    }
                                                    required={field.required}
                                                />
                                            ) : (
                                                <Input
                                                    id={id}
                                                    name={name}
                                                    type={
                                                        field.type === 'date'
                                                            ? 'date'
                                                            : field.type === 'number'
                                                              ? 'number'
                                                              : 'text'
                                                    }
                                                    defaultValue={initial}
                                                    required={field.required}
                                                />
                                            )}
                                            {pre && (
                                                <input
                                                    type="hidden"
                                                    name="wallet_items_used[]"
                                                    value={pre.walletItemId}
                                                />
                                            )}
                                        </div>
                                    );
                                })}
                            </CardContent>
                        </Card>

                        {representation && (
                            <Card>
                                <CardHeader>
                                    <CardTitle>Right to represent you</CardTitle>
                                </CardHeader>
                                <CardContent className="space-y-3 text-sm">
                                    <p className="text-stone-700">
                                        {orgName} needs your permission to put you forward
                                        {representation.opportunityRef ? (
                                            <>
                                                {' '}
                                                for buyer opportunity{' '}
                                                <span className="font-mono">{representation.opportunityRef}</span>
                                            </>
                                        ) : (
                                            ' for this role'
                                        )}
                                        . This is separate from the collection notice.
                                    </p>
                                    {representation.duplicate && (
                                        <div
                                            role="alert"
                                            className="space-y-2 rounded-lg border border-amber-300 bg-amber-50 p-3 text-amber-900"
                                        >
                                            <p className="font-semibold">
                                                Another agency already has your consent for this opportunity.
                                            </p>
                                            <p>
                                                If two agencies submit you for the same opportunity, the buyer usually
                                                withdraws both submissions and you are out of the running. Check which
                                                agency you want to represent you before you continue. You can revoke the
                                                other consent from your Recruvault account.
                                            </p>
                                            <label className="flex items-start gap-2">
                                                <input
                                                    type="checkbox"
                                                    name="representation_duplicate_ack"
                                                    required
                                                    className="mt-0.5"
                                                />
                                                <span>
                                                    I understand the risk and still want {orgName} to represent me.
                                                </span>
                                            </label>
                                        </div>
                                    )}
                                    <label className="flex items-start gap-2">
                                        <input type="checkbox" name="representation" required className="mt-0.5" />
                                        <span>{representation.notice}</span>
                                    </label>
                                    <div>
                                        <Label htmlFor="representationExpiresAt">End date (optional)</Label>
                                        <Input
                                            id="representationExpiresAt"
                                            name="representation_expires_at"
                                            type="date"
                                            className="max-w-48"
                                        />
                                        <p className="mt-1 text-xs text-stone-500">
                                            Leave blank to keep it until you revoke it. Wording version{' '}
                                            {representation.noticeVersion}.
                                        </p>
                                    </div>
                                </CardContent>
                            </Card>
                        )}

                        <Card>
                            <CardContent className="space-y-3">
                                <label className="flex items-start gap-2 text-sm">
                                    <input type="checkbox" name="consent" required className="mt-0.5" />
                                    <span>
                                        I consent to {orgName} collecting this information for the stated purpose. I
                                        understand it is encrypted, access is audited, and it will be deleted
                                        automatically after {props.retentionDays} days.
                                    </span>
                                </label>
                                <DecisionNotice orgName={orgName} automation={props.decisionNotice.automation} />
                                {role.ndaDocumentId && (
                                    <label className="flex items-start gap-2 text-sm">
                                        <input type="checkbox" name="nda" required className="mt-0.5" />
                                        <input type="hidden" name="nda_document_id" value={role.ndaDocumentId} />
                                        <span>
                                            I have read and accept the{' '}
                                            {props.ndaViewable ? (
                                                <a
                                                    className="underline"
                                                    href={`/documents/${role.ndaDocumentId}/view`}
                                                    target="_blank"
                                                    rel="noreferrer"
                                                >
                                                    non-disclosure agreement
                                                </a>
                                            ) : (
                                                'non-disclosure agreement'
                                            )}
                                            .
                                        </span>
                                    </label>
                                )}
                                <Button type="submit" size="lg" className="w-full" disabled={processing}>
                                    {processing ? 'Submitting…' : 'Submit securely'}
                                </Button>
                                <Button
                                    type="button"
                                    variant="secondary"
                                    className="w-full"
                                    onClick={saveDraft}
                                    disabled={processing}
                                >
                                    Save draft and finish later
                                </Button>
                                <p className="text-center text-xs text-stone-500">
                                    Nothing is sent by email. Your submission goes straight into {orgName}&apos;s
                                    encrypted vault.
                                </p>
                            </CardContent>
                        </Card>
                    </>
                )}
            </Form>
        </main>
    );
}
