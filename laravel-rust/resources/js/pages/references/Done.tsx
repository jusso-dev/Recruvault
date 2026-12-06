import { CheckCircle2 } from 'lucide-react';

import { LinkShell } from '@/layouts/link-shell';

export default function Done({ outcome }: { outcome: 'responded' | 'declined' }) {
    const responded = outcome === 'responded';
    const title = responded ? 'Reference submitted' : 'Request declined';
    return (
        <LinkShell title={title}>
            <div className="space-y-3 py-4 text-center">
                <CheckCircle2 className="mx-auto h-10 w-10 text-emerald-600" aria-hidden />
                <h1 className="text-lg font-semibold">{title}</h1>
                <p className="text-sm text-stone-600">
                    {responded
                        ? 'Thank you. Your answers are encrypted and only authorised staff at the organisation can read them. This link no longer works.'
                        : 'Thanks for letting us know. You will not be contacted again about this request, and this link no longer works.'}
                </p>
            </div>
        </LinkShell>
    );
}
