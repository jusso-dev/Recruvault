import { Form, Link } from '@inertiajs/react';
import { KeyRound } from 'lucide-react';

import { FieldError } from '@/components/field-error';
import { Button, Card, CardContent, Input, Label } from '@/components/ui';
import { AuthLayout } from '@/layouts/auth-layout';

export default function ResetPassword({ token, email, valid }: { token: string; email: string; valid: boolean }) {
    return (
        <AuthLayout title="Reset password">
            <Card className="w-full max-w-md">
                <CardContent className="space-y-5 p-6">
                    <div className="flex h-10 w-10 items-center justify-center rounded-md border border-accent-tint-border bg-accent-tint text-accent">
                        <KeyRound className="h-5 w-5" aria-hidden />
                    </div>
                    <div>
                        <h1 className="text-xl font-semibold text-stone-950">
                            {valid ? 'Choose a new password' : 'Reset link expired'}
                        </h1>
                        <p className="mt-2 text-sm leading-6 text-stone-600">
                            {valid
                                ? 'Use at least eight characters. Choose a password you do not use for another service.'
                                : 'This password reset link is invalid or has expired. Request a new link to continue.'}
                        </p>
                    </div>
                    {valid && (
                        <Form action="/reset-password" method="post" className="space-y-3">
                            {({ errors, processing }) => (
                                <>
                                    <input type="hidden" name="token" value={token} />
                                    <div>
                                        <Label htmlFor="email">Email</Label>
                                        <Input
                                            id="email"
                                            name="email"
                                            type="email"
                                            value={email}
                                            readOnly
                                            autoComplete="username"
                                        />
                                        <FieldError message={errors.email} />
                                    </div>
                                    <div>
                                        <Label htmlFor="password">New password</Label>
                                        <Input
                                            id="password"
                                            name="password"
                                            type="password"
                                            minLength={8}
                                            required
                                            autoComplete="new-password"
                                        />
                                        <FieldError message={errors.password} />
                                    </div>
                                    <div>
                                        <Label htmlFor="password_confirmation">Confirm new password</Label>
                                        <Input
                                            id="password_confirmation"
                                            name="password_confirmation"
                                            type="password"
                                            minLength={8}
                                            required
                                            autoComplete="new-password"
                                        />
                                    </div>
                                    <Button type="submit" className="w-full" disabled={processing}>
                                        {processing ? 'Updating…' : 'Update password'}
                                    </Button>
                                </>
                            )}
                        </Form>
                    )}
                    <Link
                        href={valid ? '/sign-in' : '/forgot-password'}
                        className="inline-flex text-sm font-medium text-accent underline underline-offset-4"
                    >
                        {valid ? 'Back to sign in' : 'Request a new link'}
                    </Link>
                </CardContent>
            </Card>
        </AuthLayout>
    );
}
