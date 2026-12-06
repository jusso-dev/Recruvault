import { LinkShell } from '@/layouts/link-shell';

const COPY = {
    invalid: ['This link is not valid', 'Check you copied the full link, or contact the recruiter who sent it.'],
    revoked: [
        'This link is no longer active',
        'The sender has revoked this secure link. Contact the recruiter who sent it if you still need to respond.',
    ],
    completed: [
        'Already completed',
        'A response has already been submitted through this link. Secure links are single-purpose.',
    ],
    expired: [
        'This link has expired',
        'For your security, secure links stop working after their expiry. Ask the recruiter to send a new one.',
    ],
} as const;

export default function Closed({ reason }: { reason: keyof typeof COPY }) {
    const [title, body] = COPY[reason] ?? COPY.invalid;
    return (
        <LinkShell title={title}>
            <h1 className="text-lg font-semibold">{title}</h1>
            <p className="mt-2 text-sm text-stone-600">{body}</p>
        </LinkShell>
    );
}
