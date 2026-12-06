import { Form, router } from '@inertiajs/react';
import { useState } from 'react';

import { BrandMark } from '@/components/brand-mark';
import { FieldError } from '@/components/field-error';
import { KeyForm } from '@/components/key-form';
import { SignOutButton } from '@/components/sign-out-button';
import { Button, Card, CardContent, Input, Label } from '@/components/ui';
import { VaultKeyFields } from '@/components/vault-key-fields';
import { AuthLayout } from '@/layouts/auth-layout';

interface Props {
    signedIn: boolean;
    emailVerified: boolean;
    email: string | null;
}

/**
 * First-owner setup in three resumable steps: create or sign in to the owner account, verify its
 * email, then present the operator's bootstrap token with the organisation and its key.
 */
export default function Setup({ signedIn, emailVerified, email }: Props) {
    const [mode, setMode] = useState<'create' | 'sign-in'>('create');
    const step = !signedIn ? 1 : !emailVerified ? 2 : 3;

    return (
        <AuthLayout title="Set up your recruiter workspace">
            <Card className="w-full max-w-2xl overflow-hidden">
                <div className="border-b border-stone-200 bg-stone-100/65 px-6 py-5">
                    <div className="flex items-center gap-3">
                        <BrandMark size={40} />
                        <div>
                            <p className="font-semibold tracking-tight text-stone-950">Recruvault</p>
                            <p className="text-xs text-stone-500">One-time workspace setup</p>
                        </div>
                    </div>
                </div>
                <CardContent className="space-y-6 p-6 sm:p-8">
                    <div>
                        <p className="text-sm font-medium text-accent">First owner · step {step} of 3</p>
                        <h1 className="mt-1 text-2xl font-semibold tracking-tight text-stone-950">
                            Set up your recruiter workspace
                        </h1>
                        <p className="mt-2 max-w-xl text-sm leading-6 text-stone-600">
                            Create the owner account, verify its email address, then create the organisation with the
                            bootstrap token your operator provisioned.
                        </p>
                    </div>

                    {step === 1 && (
                        <Form
                            action={mode === 'create' ? '/sign-up' : '/sign-in'}
                            method="post"
                            transform={(data) => ({
                                ...data,
                                name: `${data.firstName ?? ''} ${data.lastName ?? ''}`.trim(),
                                next: '/setup',
                            })}
                            className="space-y-5"
                        >
                            {({ errors, processing }) => (
                                <>
                                    {mode === 'create' && (
                                        <div className="grid gap-4 sm:grid-cols-2">
                                            <div>
                                                <Label htmlFor="firstName">First name</Label>
                                                <Input
                                                    id="firstName"
                                                    name="firstName"
                                                    required
                                                    autoComplete="given-name"
                                                />
                                            </div>
                                            <div>
                                                <Label htmlFor="lastName">Last name</Label>
                                                <Input
                                                    id="lastName"
                                                    name="lastName"
                                                    required
                                                    autoComplete="family-name"
                                                />
                                            </div>
                                        </div>
                                    )}
                                    <div>
                                        <Label htmlFor="email">Work email</Label>
                                        <Input id="email" name="email" type="email" required autoComplete="email" />
                                        <FieldError message={errors.email} />
                                    </div>
                                    <div>
                                        <Label htmlFor="password">Password</Label>
                                        <Input
                                            id="password"
                                            name="password"
                                            type="password"
                                            required
                                            minLength={8}
                                            autoComplete={mode === 'create' ? 'new-password' : 'current-password'}
                                        />
                                        <FieldError message={errors.password} />
                                    </div>
                                    <Button type="submit" className="w-full" disabled={processing}>
                                        {processing
                                            ? 'Working…'
                                            : mode === 'create'
                                              ? 'Create owner account'
                                              : 'Sign in'}
                                    </Button>
                                    <Button
                                        type="button"
                                        variant="ghost"
                                        className="w-full"
                                        onClick={() => setMode(mode === 'create' ? 'sign-in' : 'create')}
                                    >
                                        {mode === 'create'
                                            ? 'Already created the owner account? Sign in'
                                            : 'Create a new owner account'}
                                    </Button>
                                </>
                            )}
                        </Form>
                    )}

                    {step === 2 && (
                        <div className="space-y-4">
                            <p className="text-sm leading-6 text-stone-600">
                                Open the verification link sent to {email}. It brings you back here. Setup cannot finish
                                until the address is verified.
                            </p>
                            <div className="flex flex-col gap-2 sm:flex-row">
                                <Button type="button" onClick={() => router.post('/verify-email')}>
                                    Resend verification email
                                </Button>
                                <Button type="button" variant="secondary" onClick={() => router.reload()}>
                                    I’ve verified my email
                                </Button>
                            </div>
                            <SignOutButton />
                        </div>
                    )}

                    {step === 3 && (
                        <KeyForm action="/setup" className="space-y-5">
                            {(busy) => (
                                <>
                                    <p className="text-sm text-stone-600">Signed in as {email}.</p>
                                    <div>
                                        <Label htmlFor="organisationName">Organisation name</Label>
                                        <Input
                                            id="organisationName"
                                            name="organisationName"
                                            required
                                            placeholder="Acme Talent Pty Ltd"
                                        />
                                    </div>
                                    <div>
                                        <Label htmlFor="bootstrapToken">Bootstrap token</Label>
                                        <Input
                                            id="bootstrapToken"
                                            name="bootstrapToken"
                                            type="password"
                                            required
                                            autoComplete="off"
                                        />
                                        <p className="mt-1 text-xs text-stone-500">
                                            The operator sets this as BOOTSTRAP_TOKEN. It works once and closes setup.
                                        </p>
                                    </div>
                                    <VaultKeyFields />
                                    <Button type="submit" className="w-full" disabled={busy}>
                                        {busy ? 'Creating workspace…' : 'Create workspace'}
                                    </Button>
                                </>
                            )}
                        </KeyForm>
                    )}
                </CardContent>
            </Card>
        </AuthLayout>
    );
}
