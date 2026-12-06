import { Form, Link, router } from '@inertiajs/react';
import { useRef, useState } from 'react';

import { FieldError } from '@/components/field-error';
import { useToast } from '@/components/toast';
import { Button, Card, CardContent, Input, Label } from '@/components/ui';
import { AuthLayout } from '@/layouts/auth-layout';
import { signInWithPasskey } from '@/lib/passkeys';

export default function SignIn({ next }: { next: string | null }) {
    const { showToast } = useToast();
    const email = useRef<HTMLInputElement>(null);
    const [busy, setBusy] = useState(false);

    function sendMagicLink() {
        const address = email.current?.value;
        if (!address) {
            email.current?.focus();
            showToast({
                tone: 'info',
                title: 'Enter your email first',
                message: 'We need your email address before we can send a sign-in link.',
            });
            return;
        }
        router.post('/magic-link', { email: address, next }, { preserveScroll: true });
    }

    async function usePasskey() {
        setBusy(true);
        try {
            router.visit(await signInWithPasskey(next));
        } catch {
            showToast({ tone: 'error', message: 'We couldn’t use your passkey. Try again or use your password.' });
        } finally {
            setBusy(false);
        }
    }

    return (
        <AuthLayout title="Sign in">
            <Card className="w-full max-w-md">
                <CardContent className="space-y-4">
                    <h1 className="text-xl font-semibold">Sign in</h1>
                    <Form action="/sign-in" method="post" className="space-y-3" resetOnError={['password']}>
                        {({ errors, processing }) => (
                            <>
                                <input type="hidden" name="next" value={next ?? ''} />
                                <div>
                                    <Label htmlFor="email">Email</Label>
                                    <Input
                                        ref={email}
                                        id="email"
                                        name="email"
                                        type="email"
                                        required
                                        autoComplete="email webauthn"
                                    />
                                    <FieldError message={errors.email} />
                                </div>
                                <div>
                                    <div className="flex items-center justify-between gap-3">
                                        <Label htmlFor="password">Password</Label>
                                        <Link
                                            href="/forgot-password"
                                            className="mb-1.5 text-xs font-medium text-accent underline-offset-4 hover:underline"
                                        >
                                            Forgot password?
                                        </Link>
                                    </div>
                                    <Input
                                        id="password"
                                        name="password"
                                        type="password"
                                        autoComplete="current-password"
                                    />
                                    <FieldError message={errors.password} />
                                </div>
                                <Button type="submit" className="w-full" disabled={processing || busy}>
                                    {processing ? 'Signing in…' : 'Sign in'}
                                </Button>
                            </>
                        )}
                    </Form>
                    <div className="grid grid-cols-2 gap-2">
                        <Button variant="secondary" onClick={sendMagicLink} disabled={busy}>
                            Email me a link
                        </Button>
                        <Button variant="secondary" onClick={usePasskey} disabled={busy}>
                            Use a passkey
                        </Button>
                    </div>
                    <p className="text-sm text-stone-600">
                        New here?{' '}
                        <Link
                            href={next ? `/sign-up?next=${encodeURIComponent(next)}` : '/sign-up'}
                            className="font-medium underline"
                        >
                            Create an account
                        </Link>
                    </p>
                </CardContent>
            </Card>
        </AuthLayout>
    );
}
