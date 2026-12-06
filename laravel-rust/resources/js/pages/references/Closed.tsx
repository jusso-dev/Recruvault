import { LinkShell } from '@/layouts/link-shell';

const COPY = {
    invalid: ['This link is not valid', 'Check you copied the full link from the email.'],
    revoked: [
        'This reference request was withdrawn',
        'The candidate withdrew this request or its data was deleted. No response is needed.',
    ],
    completed: ['Already completed', 'A response to this reference request has already been recorded. Thank you.'],
    expired: [
        'This link has expired',
        'For security, reference links stop working after their expiry. No further action is needed.',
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
