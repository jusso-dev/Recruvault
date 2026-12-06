import { Head } from '@inertiajs/react';
import type { ReactNode } from 'react';

import { Card, CardContent } from '@/components/ui';

export function LinkShell({ title, children }: { title: string; children: ReactNode }) {
    return (
        <>
            <Head title={title} />
            <main className="flex min-h-screen items-center justify-center bg-stone-50 p-4">
                <Card className="w-full max-w-md">
                    <CardContent>{children}</CardContent>
                </Card>
            </main>
        </>
    );
}
