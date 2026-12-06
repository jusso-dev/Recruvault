import { KeyForm } from '@/components/key-form';
import { Button, Card, CardContent, Input, Label } from '@/components/ui';
import { AuthLayout } from '@/layouts/auth-layout';

export default function Unlock({ passphrase, next }: { passphrase: boolean; next: string }) {
    return (
        <AuthLayout title="Unlock encryption key">
            <Card className="w-full max-w-lg">
                <CardContent className="space-y-4 p-6">
                    <h1 className="text-xl font-semibold">Unlock encryption key</h1>
                    <p className="text-sm leading-6 text-stone-600">
                        Sign-in proves who you are. This key proves you can read the workspace. A password reset does
                        not replace it. Closing the browser locks it again. If the key is gone, Recruvault cannot open
                        the existing career records.
                    </p>
                    <KeyForm action="/vault/unlock" className="space-y-4">
                        {(busy) => (
                            <>
                                <input type="hidden" name="next" value={next} />
                                {passphrase ? (
                                    <div>
                                        <Label htmlFor="passphrase">Passphrase</Label>
                                        <Input
                                            id="passphrase"
                                            name="passphrase"
                                            type="password"
                                            required
                                            autoComplete="current-password"
                                        />
                                    </div>
                                ) : (
                                    <div>
                                        <Label htmlFor="encryptionKey">Encryption key</Label>
                                        <Input
                                            id="encryptionKey"
                                            name="encryptionKey"
                                            type="password"
                                            required
                                            autoComplete="off"
                                        />
                                    </div>
                                )}
                                <Button type="submit" className="w-full" disabled={busy}>
                                    {busy ? 'Unlocking…' : 'Unlock vault'}
                                </Button>
                            </>
                        )}
                    </KeyForm>
                </CardContent>
            </Card>
        </AuthLayout>
    );
}
