import { useState, type FormEvent, type ReactNode } from 'react';

import { useToast } from '@/components/toast';
import { formObject, submitJson } from '@/lib/http';

/**
 * Posts key material as JSON so it never reaches the session as flashed old input, then follows
 * the server's redirect.
 */
export function KeyForm({
    action,
    className,
    children,
}: {
    action: string;
    className?: string;
    children: (busy: boolean) => ReactNode;
}) {
    const { showToast } = useToast();
    const [busy, setBusy] = useState(false);

    async function onSubmit(event: FormEvent<HTMLFormElement>) {
        event.preventDefault();
        setBusy(true);
        try {
            await submitJson(action, formObject(event.currentTarget));
        } catch (error) {
            showToast({ tone: 'error', message: error instanceof Error ? error.message : 'Something went wrong.' });
        } finally {
            setBusy(false);
        }
    }

    return (
        <form onSubmit={onSubmit} className={className}>
            {children(busy)}
        </form>
    );
}
