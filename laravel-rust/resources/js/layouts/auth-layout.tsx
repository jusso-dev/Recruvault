import { Head, Link } from '@inertiajs/react';
import type { ReactNode } from 'react';

import { BrandMark } from '@/components/brand-mark';

/** Centred card layout for sign-in, sign-up, and key pages. */
export function AuthLayout({ title, children }: { title: string; children: ReactNode }) {
    return (
        <>
            <Head title={title} />
            <main className="flex min-h-screen flex-1 flex-col items-center justify-center bg-stone-50 p-4">
                <Link href="/" className="mb-6 flex items-center gap-2 text-stone-900" aria-label="Recruvault home">
                    <BrandMark size={28} />
                    <span className="text-base font-semibold tracking-tight">Recruvault</span>
                </Link>
                {children}
            </main>
        </>
    );
}
