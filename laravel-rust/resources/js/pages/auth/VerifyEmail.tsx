import { Form } from '@inertiajs/react';
import { MailCheck } from 'lucide-react';

import { SignOutButton } from '@/components/sign-out-button';
import { Button, ButtonLink, Card, CardContent } from '@/components/ui';
import { AuthLayout } from '@/layouts/auth-layout';

export default function VerifyEmail({ email }: { email: string }) {
    return (
        <AuthLayout title="Verify your email">
            <Card className="w-full max-w-md">
                <CardContent className="space-y-5 p-6">
                    <div className="flex h-10 w-10 items-center justify-center rounded-md border border-accent-tint-border bg-accent-tint text-accent">
                        <MailCheck className="h-5 w-5" aria-hidden />
                    </div>
                    <div>
                        <p className="text-sm font-medium text-accent">Account verification</p>
                        <h1 className="mt-1 text-2xl font-semibold tracking-tight text-stone-950">Verify your email</h1>
                        <p className="mt-3 text-sm leading-6 text-stone-600">
                            We sent a verification link to{' '}
                            <strong className="font-semibold text-stone-800">{email}</strong>. Open it to confirm your
                            address and continue.
                        </p>
                    </div>
                    <div className="rounded-md border border-stone-200 bg-stone-100/70 p-4 text-sm leading-6 text-stone-600">
                        The link expires in one hour. Check your spam folder if it does not arrive within a few minutes.
                    </div>
                    <div className="flex flex-col gap-2 sm:flex-row">
                        <Form action="/verify-email" method="post">
                            {({ processing }) => (
                                <Button type="submit" disabled={processing}>
                                    {processing ? 'Sending…' : 'Resend verification email'}
                                </Button>
                            )}
                        </Form>
                        <ButtonLink href="/verify-email" variant="secondary">
                            I’ve verified my email
                        </ButtonLink>
                    </div>
                    <div className="border-t border-stone-200 pt-3">
                        <SignOutButton />
                    </div>
                </CardContent>
            </Card>
        </AuthLayout>
    );
}
