import { KeyForm } from '@/components/key-form';
import { Button, Card, CardContent } from '@/components/ui';
import { VaultKeyFields } from '@/components/vault-key-fields';
import { AuthLayout } from '@/layouts/auth-layout';

export default function Enroll() {
    return (
        <AuthLayout title="Create your encryption key">
            <Card className="w-full max-w-lg">
                <CardContent className="space-y-4 p-6">
                    <h1 className="text-xl font-semibold">Create your encryption key</h1>
                    <p className="text-sm leading-6 text-stone-600">
                        Career records stay unreadable until this key is enrolled. The server can use it only while this
                        session is unlocked. A database copy alone does not reveal it. There is no reset. Losing the key
                        means those records cannot be opened again.
                    </p>
                    <KeyForm action="/vault/enroll" className="space-y-4">
                        {(busy) => (
                            <>
                                <VaultKeyFields />
                                <Button type="submit" className="w-full" disabled={busy}>
                                    {busy ? 'Saving…' : 'Save encryption key'}
                                </Button>
                            </>
                        )}
                    </KeyForm>
                </CardContent>
            </Card>
        </AuthLayout>
    );
}
