import { router } from '@inertiajs/react';

import { Button } from '@/components/ui';

export function SignOutButton({ className }: { className?: string }) {
    return (
        <Button type="button" variant="ghost" className={className} onClick={() => router.post('/sign-out')}>
            Sign out
        </Button>
    );
}
