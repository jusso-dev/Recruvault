import {
    startAuthentication,
    startRegistration,
    type PublicKeyCredentialCreationOptionsJSON,
    type PublicKeyCredentialRequestOptionsJSON,
} from '@simplewebauthn/browser';

import { postJson } from '@/lib/http';

/** webauthn-rs wraps its options as `{ publicKey }`; the browser library wants the inside. */
interface Wrapped<T> {
    publicKey: T;
}

export async function signInWithPasskey(next: string | null): Promise<string> {
    const challenge = await postJson<Wrapped<PublicKeyCredentialRequestOptionsJSON>>('/passkeys/challenge');
    const credential = await startAuthentication({ optionsJSON: challenge.publicKey });
    const result = await postJson<{ redirect: string }>('/passkeys/authenticate', { credential, next });
    return result.redirect;
}

export async function registerPasskey(name: string | null): Promise<void> {
    const challenge = await postJson<Wrapped<PublicKeyCredentialCreationOptionsJSON>>('/account/passkeys/options');
    const credential = await startRegistration({ optionsJSON: challenge.publicKey });
    await postJson('/account/passkeys', { credential, name });
}
