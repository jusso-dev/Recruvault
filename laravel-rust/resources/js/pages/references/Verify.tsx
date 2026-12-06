import { Form, router } from '@inertiajs/react';
import { useState } from 'react';

import { FieldError } from '@/components/field-error';
import { Button, Input, Label } from '@/components/ui';
import { LinkShell } from '@/layouts/link-shell';

interface Props {
    token: string;
    orgName: string;
    roleTitle: string;
    candidateName: string;
    maskedEmail: string;
}

export default function Verify({ token, orgName, roleTitle, candidateName, maskedEmail }: Props) {
    const [stage, setStage] = useState<'start' | 'code'>('start');
    const [busy, setBusy] = useState(false);

    function sendCode() {
        setBusy(true);
        router.post(
            `/ref/${token}/code`,
            {},
            { preserveScroll: true, onSuccess: () => setStage('code'), onFinish: () => setBusy(false) },
        );
    }

    return (
        <LinkShell title={`Reference request for ${candidateName}`}>
            <h1 className="text-lg font-semibold">Reference request for {candidateName}</h1>
            <p className="mt-1 text-sm font-medium text-stone-800">
                {roleTitle} · {orgName}
            </p>
            <p className="mt-3 text-sm text-stone-600">
                {candidateName} nominated you as a referee and agreed to {orgName} contacting you about this application
                only. To make sure it&apos;s really you, we&apos;ll send a one-time code to{' '}
                <strong>{maskedEmail}</strong>.
            </p>
            <div className="mt-4">
                {stage === 'start' ? (
                    <Button onClick={sendCode} disabled={busy} className="w-full">
                        {busy ? 'Sending…' : 'Send me the code'}
                    </Button>
                ) : (
                    <Form action={`/ref/${token}/verify`} method="post" className="space-y-3">
                        {({ errors, processing }) => (
                            <>
                                <div>
                                    <Label htmlFor="code">Enter the 6-digit code</Label>
                                    <Input
                                        id="code"
                                        name="code"
                                        inputMode="numeric"
                                        pattern="[0-9]{6}"
                                        maxLength={6}
                                        required
                                        autoFocus
                                        autoComplete="one-time-code"
                                        className="text-center text-lg tracking-[0.5em]"
                                    />
                                    <FieldError message={errors.code} />
                                </div>
                                <Button type="submit" disabled={processing} className="w-full">
                                    {processing ? 'Verifying…' : 'Verify and continue'}
                                </Button>
                                <button
                                    type="button"
                                    onClick={sendCode}
                                    className="w-full text-center text-sm text-stone-500 underline"
                                    disabled={busy}
                                >
                                    Send a new code
                                </button>
                            </>
                        )}
                    </Form>
                )}
            </div>
            <p className="mt-4 text-xs text-stone-500">
                Privacy: Recruvault uses your email address only to send this request. {orgName} never sees your email
                or phone number, and your answers are encrypted and deleted on the organisation&apos;s retention
                schedule.
            </p>
        </LinkShell>
    );
}
