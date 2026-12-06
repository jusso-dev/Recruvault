import { KeyForm } from '@/components/key-form';
import { Button, Card, CardContent, Input, Label } from '@/components/ui';
import { VaultKeyFields } from '@/components/vault-key-fields';
import { AuthLayout } from '@/layouts/auth-layout';

export default function Onboarding() {
    return (
        <AuthLayout title="Create your organisation">
            <Card className="w-full max-w-md">
                <CardContent className="space-y-4">
                    <h1 className="text-xl font-semibold">Create your organisation</h1>
                    <p className="text-sm text-stone-600">
                        You&apos;ll be the owner: full control over users, roles, retention, and branding.
                    </p>
                    <KeyForm action="/organisations" className="space-y-3">
                        {(busy) => (
                            <>
                                <div>
                                    <Label htmlFor="name">Organisation name</Label>
                                    <Input id="name" name="name" required placeholder="Acme Talent Pty Ltd" />
                                </div>
                                <VaultKeyFields />
                                <Button type="submit" className="w-full" disabled={busy}>
                                    {busy ? 'Creating…' : 'Create organisation'}
                                </Button>
                            </>
                        )}
                    </KeyForm>
                </CardContent>
            </Card>
        </AuthLayout>
    );
}
