import type { ReactNode } from 'react';

import { FlashToasts } from '@/components/flash-toasts';

/** Every page renders inside this, within the Inertia tree, so flash data reaches the toasts. */
export function FlashLayout({ children }: { children: ReactNode }) {
    return (
        <>
            <FlashToasts />
            {children}
        </>
    );
}
