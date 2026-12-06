import { Head } from '@inertiajs/react';
import { CheckCircle2 } from 'lucide-react';

import { OptInForm, type PoolDefaults } from '@/components/talent-pool';
import { ButtonLink, Card, CardContent } from '@/components/ui';

interface Props {
    talentPoolOffer: { orgId: string; orgName: string; optedIn: boolean; defaults: PoolDefaults } | null;
}

export default function Done({ talentPoolOffer }: Props) {
    return (
        <>
            <Head title="Submitted securely" />
            <main className="flex min-h-screen items-center justify-center bg-stone-50 p-4">
                <div className="w-full max-w-md space-y-4">
                    <Card className="text-center">
                        <CardContent className="space-y-3 py-8">
                            <CheckCircle2 className="mx-auto h-10 w-10 text-emerald-600" aria-hidden />
                            <h1 className="text-lg font-semibold">Submitted securely</h1>
                            <p className="text-sm text-stone-600">
                                Your information is encrypted in the organisation&apos;s vault. A confirmation email
                                with the retention period and how to request deletion is on its way.
                            </p>
                            {!talentPoolOffer && (
                                <>
                                    <p className="text-sm text-stone-600">
                                        Want to reuse these details next time in one tap?
                                    </p>
                                    <ButtonLink href="/sign-up?type=seeker" variant="secondary">
                                        Create a free wallet
                                    </ButtonLink>
                                </>
                            )}
                        </CardContent>
                    </Card>
                    {talentPoolOffer && (
                        <Card>
                            <CardContent className="space-y-3">
                                <h2 className="text-base font-semibold">
                                    Keep me in mind for future roles at {talentPoolOffer.orgName}
                                </h2>
                                {talentPoolOffer.optedIn ? (
                                    <p className="text-sm text-stone-600">
                                        You already allow {talentPoolOffer.orgName} to consider you for future roles.
                                        Manage this from Applications.
                                    </p>
                                ) : (
                                    <OptInForm
                                        orgId={talentPoolOffer.orgId}
                                        orgName={talentPoolOffer.orgName}
                                        defaults={talentPoolOffer.defaults}
                                    />
                                )}
                            </CardContent>
                        </Card>
                    )}
                </div>
            </main>
        </>
    );
}
