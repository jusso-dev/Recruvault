import { ButtonLink } from '@/components/ui';
import { LinkShell } from '@/layouts/link-shell';

export default function AccountDeleted() {
    return (
        <LinkShell title="Account deleted">
            <h1 className="text-lg font-semibold">Your account has been deleted</h1>
            <p className="mt-2 text-sm leading-6 text-stone-600">
                Sign-in methods, sessions, and API keys were revoked, and the encryption keys for your career record
                were destroyed. A confirmation email is on its way. This account cannot sign in again.
            </p>
            <ButtonLink href="/" variant="secondary" className="mt-4">
                Return home
            </ButtonLink>
        </LinkShell>
    );
}
