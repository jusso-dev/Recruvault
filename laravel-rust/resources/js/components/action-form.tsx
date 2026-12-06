import type { FormComponentRef } from '@inertiajs/core';
import { Form } from '@inertiajs/react';
import { useId, useRef, useState, type ReactNode } from 'react';

import { Button } from '@/components/ui';
import { cn } from '@/lib/utils';

interface ConfirmOptions {
    title: string;
    body: string;
    confirmLabel: string;
}

/**
 * An Inertia form for one workspace action. The server answers with a redirect carrying a toast,
 * or, when it refuses, the reason as an error toast. Destructive actions confirm in a dialog
 * first.
 */
export function ActionForm({
    action,
    method = 'post',
    resetOnSuccess,
    confirm,
    className,
    children,
}: {
    action: string;
    method?: 'post' | 'put' | 'patch' | 'delete';
    resetOnSuccess?: boolean;
    confirm?: ConfirmOptions;
    className?: string;
    children: ReactNode;
}) {
    const form = useRef<FormComponentRef>(null);
    const dialog = useRef<HTMLDialogElement>(null);
    const confirmed = useRef(false);
    const [confirming, setConfirming] = useState(false);
    const titleId = useId();
    const bodyId = useId();

    function close(proceed: boolean) {
        dialog.current?.close();
        setConfirming(false);
        if (proceed) {
            confirmed.current = true;
            form.current?.submit();
        }
    }

    return (
        <Form
            ref={form}
            action={action}
            method={method}
            options={{ preserveScroll: true }}
            resetOnSuccess={resetOnSuccess}
            onBefore={() => {
                if (!confirm || confirmed.current) {
                    confirmed.current = false;
                    return true;
                }
                setConfirming(true);
                dialog.current?.showModal();
                return false;
            }}
            className={className}
        >
            {({ processing }) => (
                <>
                    <fieldset disabled={processing} className={cn('contents', processing && 'opacity-60')}>
                        {children}
                    </fieldset>
                    {confirm && (
                        <dialog
                            ref={dialog}
                            aria-labelledby={titleId}
                            aria-describedby={bodyId}
                            onCancel={(event) => {
                                event.preventDefault();
                                close(false);
                            }}
                            className="m-auto w-[calc(100%-2rem)] max-w-md rounded-lg border border-stone-200 bg-white p-0 text-stone-900 shadow-[0_12px_32px_rgba(41,37,36,0.14)] backdrop:bg-stone-950/40"
                        >
                            {confirming && (
                                <>
                                    <div className="space-y-2 p-5">
                                        <h2 id={titleId} className="text-base font-semibold">
                                            {confirm.title}
                                        </h2>
                                        <p id={bodyId} className="text-sm leading-6 text-stone-600">
                                            {confirm.body}
                                        </p>
                                    </div>
                                    <div className="flex justify-end gap-2 border-t border-stone-100 px-5 py-3">
                                        <Button
                                            type="button"
                                            variant="secondary"
                                            autoFocus
                                            onClick={() => close(false)}
                                        >
                                            Cancel
                                        </Button>
                                        <Button type="button" variant="destructive" onClick={() => close(true)}>
                                            {confirm.confirmLabel}
                                        </Button>
                                    </div>
                                </>
                            )}
                        </dialog>
                    )}
                </>
            )}
        </Form>
    );
}
