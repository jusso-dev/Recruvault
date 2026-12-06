import { Form, Link, usePage } from '@inertiajs/react';
import { Mail } from 'lucide-react';

import { FieldError } from '@/components/field-error';
import { Button, Card, CardContent, Input, Label } from '@/components/ui';
import { AuthLayout } from '@/layouts/auth-layout';

export default function ForgotPassword() {
    const sent = Boolean(usePage().props.status);

    return (
        <AuthLayout title="Forgot password">
            <Card className="w-full max-w-md">
                <CardContent className="space-y-5 p-6">
                    <div className="flex h-10 w-10 items-center justify-center rounded-md border border-accent-tint-border bg-accent-tint text-accent">
                        <Mail className="h-5 w-5" aria-hidden />
                    </div>
                    <div>
                        <h1 className="text-xl font-semibold text-stone-950">
                            {sent ? 'Check your email' : 'Forgot your password?'}
                        </h1>
                        <p className="mt-2 text-sm leading-6 text-stone-600">
                            {sent
                                ? 'If an account matches that address, we sent a password reset link. It expires in one hour.'
                                : 'Enter your account email and we’ll send you a secure password reset link.'}
                        </p>
                    </div>
                    {!sent && (
                        <Form action="/forgot-password" method="post" className="space-y-3">
                            {({ errors, processing }) => (
                                <>
                                    <div>
                                        <Label htmlFor="email">Email</Label>
                                        <Input id="email" name="email" type="email" required autoComplete="email" />
                                        <FieldError message={errors.email} />
                                    </div>
                                    <Button type="submit" className="w-full" disabled={processing}>
                                        {processing ? 'Sending…' : 'Send reset link'}
                                    </Button>
                                </>
                            )}
                        </Form>
                    )}
                    <Link
                        href="/sign-in"
                        className="inline-flex text-sm font-medium text-accent underline underline-offset-4"
                    >
                        Back to sign in
                    </Link>
                </CardContent>
            </Card>
        </AuthLayout>
    );
}
