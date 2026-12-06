import { LinkShell } from '@/layouts/link-shell';

const COPY = {
    invalid: ['This link is not valid', 'Check you copied the full link, or contact the agency that sent it.'],
    revoked: [
        'This link is no longer active',
        'The timesheet was changed or resubmitted, so this link was replaced. Use the most recent email from the agency.',
    ],
    completed: [
        'Timesheet actioned',
        'A decision has been recorded for this timesheet. Each approval link works for one decision only.',
    ],
    expired: ['This link has expired', 'Approval links stop working after 14 days. Ask the agency to send a new one.'],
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
