import { Head } from '@inertiajs/react';

import { ButtonLink } from '@/components/ui';

interface Props {
    error: {
        status: number;
        message: string;
    };
}

const COPY: Record<number, { title: string; body: string }> = {
    403: {
        title: "You can't view this",
        body: "Your session may have expired, your email may be unverified, or your role doesn't allow this. Sign in again, or contact your organisation's owner.",
    },
    404: { title: 'Page not found', body: 'The page you asked for does not exist, or you do not have access to it.' },
    419: { title: 'Page expired', body: 'The page was open too long. Go back, refresh, and try again.' },
    429: { title: 'Too many requests', body: 'Wait a minute, then try again.' },
};

export default function Error({ error }: Props) {
    const copy = COPY[error.status] ?? {
        title: 'Something went wrong',
        body: 'Recruvault could not complete that request. Try again in a moment.',
    };
    // A refusal's own reason is more useful than the generic copy; server failures never show detail.
    const detail = error.status < 500 && error.message && error.message !== copy.title ? error.message : null;

    return (
        <>
            <Head title={copy.title} />
            <main className="mx-auto flex min-h-screen max-w-md flex-col items-center justify-center gap-4 px-6 text-center">
                <p className="tnum text-sm font-medium text-accent">{error.status}</p>
                <h1 className="text-xl font-bold text-stone-950">{copy.title}</h1>
                <p className="text-sm leading-6 text-stone-600">{copy.body}</p>
                {detail && <p className="text-xs text-stone-500">{detail}</p>}
                <div className="flex gap-2">
                    <ButtonLink href="/" variant="secondary">
                        Home
                    </ButtonLink>
                    <ButtonLink href="/sign-in">Sign in</ButtonLink>
                </div>
            </main>
        </>
    );
}
