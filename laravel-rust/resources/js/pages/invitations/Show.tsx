import { Form, Link } from '@inertiajs/react';
import type { ReactNode } from 'react';

import { FieldError } from '@/components/field-error';
import { SignOutButton } from '@/components/sign-out-button';
import { Button, ButtonLink, Input, Label } from '@/components/ui';
import { LinkShell } from '@/layouts/link-shell';

interface Props {
    state: 'open' | 'accepted' | 'revoked' | 'expired' | 'invalid' | 'throttled';
    token?: string;
    orgName?: string;
    role?: string;
    maskedEmail?: string;
    signedIn?: boolean;
    emailMatches?: boolean | null;
    emailVerified?: boolean;
    needsPassword?: boolean;
    blocked?: 'member' | 'career_record' | null;
}

function Notice({ title, children }: { title: string; children: ReactNode }) {
    return (
        <LinkShell title={title}>
            <h1 className="text-lg font-semibold">{title}</h1>
            <p className="mt-2 text-sm leading-6 text-stone-600">{children}</p>
        </LinkShell>
    );
}

/** Opening the link never changes an account: accepting is a separate POST. */
export default function Show(props: Props) {
    const { state, token, orgName } = props;
    switch (state) {
        case 'throttled':
            return <Notice title="Too many attempts">Wait a minute, then open the invitation again.</Notice>;
        case 'invalid':
            return (
                <Notice title="This invitation is not valid">
                    Check you copied the full link, or ask the organisation to send a new invitation.
                </Notice>
            );
        case 'accepted':
            return (
                <Notice title="Invitation already used">This invitation has been accepted. Sign in to continue.</Notice>
            );
        case 'revoked':
            return (
                <Notice title="Invitation withdrawn">
                    {orgName} withdrew this invitation. Ask them for a new one.
                </Notice>
            );
        case 'expired':
            return (
                <Notice title="Invitation expired">
                    Invitations expire after 7 days. Ask {orgName} to send a new one.
                </Notice>
            );
    }

    if (props.blocked === 'member') {
        return (
            <Notice title="Already in an organisation">
                This account already belongs to an organisation. Each account can belong to one organisation. Ask{' '}
                {orgName} to invite a different email address.
            </Notice>
        );
    }
    if (props.blocked === 'career_record') {
        return (
            <Notice title="This account holds a career record">
                This account is a job seeker account with applications, documents, or an encryption key, so it cannot
                join an organisation. Ask {orgName} to invite a different email address.
            </Notice>
        );
    }

    const here = `/invite/${token}`;
    return (
        <LinkShell title={`Join ${orgName}`}>
            <div className="space-y-3">
                <p className="text-sm font-medium text-accent">Team invitation</p>
                <h1 className="text-xl font-semibold">Join {orgName}</h1>
                <p className="text-sm leading-6 text-stone-600">
                    You have been invited to join as{' '}
                    <strong className="font-semibold text-stone-800">{props.role}</strong>. The invitation is for{' '}
                    <strong className="font-semibold text-stone-800">{props.maskedEmail}</strong>.
                </p>

                {!props.signedIn ? (
                    <>
                        <p className="text-sm leading-6 text-stone-600">
                            Sign in or create an account with the invited email address to accept.
                        </p>
                        <div className="flex flex-col gap-2 sm:flex-row">
                            <ButtonLink href={`/sign-in?next=${encodeURIComponent(here)}`}>Sign in</ButtonLink>
                            <ButtonLink href={`/sign-up?next=${encodeURIComponent(here)}`} variant="secondary">
                                Create an account
                            </ButtonLink>
                        </div>
                    </>
                ) : !props.emailMatches ? (
                    <>
                        <p role="alert" className="text-sm leading-6 text-red-800">
                            You are signed in with a different address. Sign out, then open this link again and sign in
                            with the invited address.
                        </p>
                        <SignOutButton />
                    </>
                ) : !props.emailVerified ? (
                    <p className="text-sm leading-6 text-stone-600">
                        Verify your email address first.{' '}
                        <Link href="/verify-email" className="font-medium text-accent underline">
                            Resend the verification email
                        </Link>
                        .
                    </p>
                ) : (
                    <>
                        <p className="text-sm leading-6 text-stone-600">
                            After you accept, enter the organisation encryption key to open records. Get it from the
                            organisation owner through a trusted channel. Recruvault never sends it by email.
                        </p>
                        <Form action={here} method="post" className="space-y-3">
                            {({ errors, processing }) => (
                                <>
                                    {props.needsPassword && (
                                        <div>
                                            <Label htmlFor="password">Your account password</Label>
                                            <Input
                                                id="password"
                                                name="password"
                                                type="password"
                                                autoComplete="current-password"
                                                required
                                            />
                                            <FieldError message={errors.password} />
                                        </div>
                                    )}
                                    <Button type="submit" className="w-full" disabled={processing}>
                                        Accept and join {orgName}
                                    </Button>
                                </>
                            )}
                        </Form>
                    </>
                )}
            </div>
        </LinkShell>
    );
}
