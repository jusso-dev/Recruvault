import { usePage } from '@inertiajs/react';
import { useEffect } from 'react';

import { useToast } from '@/components/toast';

/** Shows server flash data and session status as toasts, once per visit. */
export function FlashToasts() {
    const page = usePage();
    const { showToast } = useToast();
    const flash = page.flash as { toast?: unknown; error?: unknown } | undefined;
    const status = page.props.status;
    const actionError = page.props.actionError;
    // Pages without a field for an error (most workspace actions) still say why a form was refused.
    const errors = page.props.errors as Record<string, string> | undefined;
    const firstError = errors ? Object.values(errors)[0] : undefined;

    useEffect(() => {
        if (typeof actionError === 'string' && actionError) showToast({ tone: 'error', message: actionError });
        else if (typeof firstError === 'string') showToast({ tone: 'error', message: firstError });
        else if (typeof flash?.error === 'string') showToast({ tone: 'error', message: flash.error });
        else if (typeof flash?.toast === 'string') showToast({ tone: 'success', message: flash.toast });
        else if (typeof status === 'string' && status) showToast({ tone: 'info', message: status });
    }, [flash, status, actionError, firstError, showToast]);

    return null;
}
