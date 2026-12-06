import { router } from '@inertiajs/react';

import { KeyForm } from '@/components/key-form';
import { Button, Card, CardContent, Input, Label } from '@/components/ui';
import { VaultKeyFields } from '@/components/vault-key-fields';
import { AuthLayout } from '@/layouts/auth-layout';

interface RotationStatus {
    fromVersion: number;
    toVersion: number;
    state: string;
    rotated: number;
    remaining: number;
}

function CurrentKeyField({ passphrase }: { passphrase: boolean }) {
    return passphrase ? (
        <div>
            <Label htmlFor="currentPassphrase">Current passphrase</Label>
            <Input id="currentPassphrase" name="currentPassphrase" type="password" required autoComplete="off" />
        </div>
    ) : (
        <div>
            <Label htmlFor="currentEncryptionKey">Current encryption key</Label>
            <Input id="currentEncryptionKey" name="currentEncryptionKey" type="password" required autoComplete="off" />
        </div>
    );
}

export default function Rotate({
    passphrase,
    status,
    canRotate,
    legacy,
}: {
    passphrase: boolean;
    status: RotationStatus | null;
    canRotate: boolean;
    legacy: number;
}) {
    return (
        <AuthLayout title="Rotate encryption key">
            <Card className="w-full max-w-lg">
                <CardContent className="space-y-4 p-6">
                    <h1 className="text-xl font-semibold">Rotate encryption key</h1>
                    <p className="text-sm leading-6 text-stone-600">
                        Rotation rewraps each record&apos;s data key under the new key and switches over only after
                        every record verifies. It does not make copies an attacker already decrypted unreadable, and
                        backups taken before the switch still need the old key. Keep the old key until those backups
                        expire. Recruvault holds no copy of either key: a password reset or support request cannot
                        recover them.
                    </p>
                    <p className="text-sm leading-6 text-stone-600">
                        When rotation finishes, every other session must unlock again with the new key and integration
                        (API) keys issued before the switch are revoked. Issue new ones afterwards.
                    </p>
                    {status && (
                        <div className="rounded-md border border-amber-200 bg-amber-50 p-3 text-sm leading-6 text-amber-900">
                            Rotation to version {status.toVersion} is in progress: {status.rotated} rewrapped,{' '}
                            {status.remaining} remaining. Submit the same current and new key again to resume, or cancel
                            it with the current key below.
                        </div>
                    )}
                    {!canRotate ? (
                        <p className="text-sm text-stone-600">
                            Only the organisation owner can rotate the encryption key.
                        </p>
                    ) : (
                        <>
                            <KeyForm action="/vault/rotate" className="space-y-4">
                                {(busy) => (
                                    <>
                                        <CurrentKeyField passphrase={passphrase} />
                                        <VaultKeyFields />
                                        <Button type="submit" disabled={busy}>
                                            {status ? 'Resume rotation' : 'Rotate key'}
                                        </Button>
                                    </>
                                )}
                            </KeyForm>
                            {status && (
                                <KeyForm
                                    action="/vault/rotate/cancel"
                                    className="space-y-4 border-t border-stone-200 pt-4"
                                >
                                    {(busy) => (
                                        <>
                                            <p className="text-sm leading-6 text-stone-600">
                                                Cancelling moves every record back to the current key and discards the
                                                new one.
                                            </p>
                                            <CurrentKeyField passphrase={passphrase} />
                                            <Button type="submit" variant="secondary" disabled={busy}>
                                                Cancel rotation
                                            </Button>
                                        </>
                                    )}
                                </KeyForm>
                            )}
                            {legacy > 0 && (
                                <div className="space-y-3 border-t border-stone-200 pt-4">
                                    <p className="text-sm leading-6 text-stone-600">
                                        {legacy} older record{legacy === 1 ? ' is' : 's are'} still protected by the
                                        deployment key. Move them under your encryption key. They stay readable
                                        throughout.
                                    </p>
                                    <Button
                                        type="button"
                                        variant="secondary"
                                        onClick={() => router.post('/vault/legacy-migration')}
                                    >
                                        Migrate older records
                                    </Button>
                                </div>
                            )}
                        </>
                    )}
                </CardContent>
            </Card>
        </AuthLayout>
    );
}
