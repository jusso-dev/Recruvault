// Writes ciphertext produced by the TypeScript app's crypto so the Rust port can prove it reads
// the same formats. Run from the repository root:
//   node --experimental-strip-types laravel-rust/tests/fixtures/make-crypto-vectors.mjs
import { writeFileSync } from 'node:fs';
import { scryptSync, randomBytes } from 'node:crypto';
import * as vc from '../../../src/lib/vault-crypto.ts';

const crk = randomBytes(32);
const pair = vc.generateRecipientKeyPair();
const dek = randomBytes(32);
const aad = vc.fieldAad('candidate', 'owner-1', 'dek-1', 'wallet', 1);
const docAad = vc.documentAad('candidate', 'owner-1', 'doc-1', 'resume', 1);
const linkSecret = randomBytes(32).toString('base64url');
const apiSecret = 'rv_live_' + randomBytes(24).toString('base64url');
const cookieSecret = vc.newUnlockCookieSecret();
const salt = randomBytes(16);
const document = Buffer.from('%PDF-1.7 résumé ✓');

// better-auth password format: hex salt, scrypt N=16384 r=16 p=1, 64-byte key, NFKC.
const passwordSalt = randomBytes(16).toString('hex');
const passwordKey = scryptSync('correct horse battery', passwordSalt, 64, {
    N: 16384,
    r: 16,
    p: 1,
    maxmem: 128 * 16384 * 16 * 2,
});

const vectors = {
    crk: crk.toString('base64url'),
    dek: dek.toString('base64url'),
    aad,
    docAad,
    publicKey: pair.publicKey,
    privateKey: pair.privateKey,
    linkSecret,
    apiSecret,
    cookieSecret,
    verifier: vc.customerKeyVerifier(crk, 'candidate', 'owner-1'),
    crkWrap: vc.wrapWithCrk(crk, dek, aad),
    sealed: vc.sealToPublicKey(pair.publicKey, dek, aad),
    linkWrap: vc.wrapWithLinkSecret(linkSecret, dek, aad),
    credentialWrap: vc.wrapForCredential(apiSecret, crk),
    unlockCookie: vc.wrapUnlockCookie(cookieSecret, crk),
    document: document.toString('base64'),
    documentCiphertext: vc.encryptDocumentBytes(dek, document, docAad).toString('base64'),
    passphrase: 'a long passphrase ✓',
    kdfSalt: salt.toString('base64url'),
    passphraseKeyV2: vc.derivePassphraseKey('a long passphrase ✓', salt).toString('base64url'),
    passphraseKeyV1: vc
        .derivePassphraseKey('a long passphrase ✓', salt, { N: 16384, r: 8, p: 1, version: 1 })
        .toString('base64url'),
    betterAuthPassword: `${passwordSalt}:${passwordKey.toString('hex')}`,
};

writeFileSync(new URL('./crypto-vectors.json', import.meta.url), JSON.stringify(vectors, null, 2) + '\n');
console.log('wrote crypto-vectors.json');
