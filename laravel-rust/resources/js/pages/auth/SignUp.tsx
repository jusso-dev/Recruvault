import { Form, Link } from '@inertiajs/react';
import { useState } from 'react';

import { FieldError } from '@/components/field-error';
import { Button, Card, CardContent, Input, Label } from '@/components/ui';
import { AuthLayout } from '@/layouts/auth-layout';

interface Props {
    allowRecruiterSignup: boolean;
    initialType: 'org' | 'seeker';
    next: string | null;
}

export default function SignUp({ allowRecruiterSignup, initialType, next }: Props) {
    const [type, setType] = useState(initialType);

    return (
        <AuthLayout title="Create your account">
            <Card className="w-full max-w-md">
                <CardContent className="space-y-4">
                    <h1 className="text-xl font-semibold">Create your account</h1>
                    {allowRecruiterSignup ? (
                        <div className="grid grid-cols-2 gap-2" role="radiogroup" aria-label="Account type">
                            <Button
                                type="button"
                                variant={type === 'seeker' ? 'default' : 'secondary'}
                                onClick={() => setType('seeker')}
                                aria-pressed={type === 'seeker'}
                            >
                                Job seeker
                            </Button>
                            <Button
                                type="button"
                                variant={type === 'org' ? 'default' : 'secondary'}
                                onClick={() => setType('org')}
                                aria-pressed={type === 'org'}
                            >
                                Recruiter / organisation
                            </Button>
                        </div>
                    ) : (
                        <p className="rounded-md border border-stone-200 bg-stone-100/70 p-3 text-sm leading-5 text-stone-600">
                            This registration form is for job seekers. The organisation owner account is created through
                            the one-time setup page.
                        </p>
                    )}
                    <Form action="/sign-up" method="post" className="space-y-3" resetOnError={['password']}>
                        {({ errors, processing }) => (
                            <>
                                <input type="hidden" name="account_type" value={type} />
                                <input type="hidden" name="next" value={next ?? ''} />
                                <div>
                                    <Label htmlFor="name">Full name</Label>
                                    <Input id="name" name="name" required autoComplete="name" />
                                    <FieldError message={errors.name} />
                                </div>
                                <div>
                                    <Label htmlFor="email">Email</Label>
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
                                        autoComplete="new-password"
                                    />
                                    <FieldError message={errors.password} />
                                </div>
                                <Button type="submit" className="w-full" disabled={processing}>
                                    {processing ? 'Creating account…' : 'Create account'}
                                </Button>
                            </>
                        )}
                    </Form>
                    <p className="text-sm text-stone-600">
                        Already have an account?{' '}
                        <Link
                            href={next ? `/sign-in?next=${encodeURIComponent(next)}` : '/sign-in'}
                            className="font-medium text-accent underline underline-offset-4"
                        >
                            Sign in
                        </Link>
                    </p>
                    {type === 'seeker' && (
                        <p className="text-xs leading-5 text-stone-500">
                            Job seeker accounts are free. Your data is private by default and is shared only with your
                            explicit consent.
                        </p>
                    )}
                </CardContent>
            </Card>
        </AuthLayout>
    );
}
