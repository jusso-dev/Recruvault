import '../css/app.css';
import { createInertiaApp, router } from '@inertiajs/react';
import type { ReactElement } from 'react';

import { ToastProvider } from '@/components/toast';
import { FlashToasts } from '@/components/flash-toasts';

void createInertiaApp({
    serverHead: true,
    title: (title) => (title ? `${title} · Recruvault` : 'Recruvault'),
    progress: {
        color: 'oklch(0.46 0.132 24)',
    },
    withApp: (app: ReactElement) => (
        <ToastProvider>
            <FlashToasts />
            {app}
        </ToastProvider>
    ),
});

if (import.meta.env.DEV && typeof document !== 'undefined') {
    document.addEventListener('laravel:restarted', (event) => {
        event.preventDefault();
        router.reload();
    });
}
