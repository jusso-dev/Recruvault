import { ActionForm } from '@/components/action-form';
import { AppShell, type Shell } from '@/components/app-shell';
import { ClearanceRecordCard, type ClearanceRecord } from '@/components/clearance';
import { Badge, Button, Card, CardContent, CardHeader, CardTitle, Input, Label, Select } from '@/components/ui';

interface Props {
    shell: Shell;
    items: { id: string; type: string; label: string; value: string }[];
    types: { type: string; label: string }[];
    shares: {
        id: string;
        orgName: string;
        consentedAt: string;
        revoked: boolean;
        purged: boolean;
        keptUntil: string | null;
    }[];
    profile: { discoverable: boolean; clearanceLevel: string | null; location: string | null; skills: string[] } | null;
    clearance: ClearanceRecord | null;
}

export default function Wallet({ shell, items, types, shares, profile, clearance }: Props) {
    const missingTypes = types.filter((t) => !items.some((i) => i.type === t.type));

    return (
        <AppShell title="Profile and credentials" shell={shell}>
            <div className="max-w-5xl space-y-8">
                <header>
                    <p className="text-sm font-medium text-accent">Your career record</p>
                    <h1 className="mt-1 text-[1.9rem] font-semibold tracking-[-0.035em] text-stone-950">
                        Profile and credentials
                    </h1>
                    <p className="mt-2 max-w-3xl text-sm leading-6 text-stone-500">
                        Keep your professional details, discovery preferences, and sharing controls current. Nothing is
                        shared without your explicit consent.
                    </p>
                </header>

                <Card>
                    <CardHeader>
                        <div className="flex items-center justify-between gap-3">
                            <CardTitle>Reusable credentials</CardTitle>
                            <Badge>{items.length} stored</Badge>
                        </div>
                    </CardHeader>
                    <CardContent className="space-y-4">
                        {items.length === 0 ? (
                            <p className="text-sm text-stone-500">No credentials stored yet.</p>
                        ) : (
                            <ul className="divide-y divide-stone-100">
                                {items.map((item) => (
                                    <li key={item.id} className="flex items-start justify-between gap-4 py-3 text-sm">
                                        <div className="min-w-0">
                                            <p className="font-medium text-stone-800">{item.label}</p>
                                            <p className="mt-0.5 truncate text-stone-500">{item.value}</p>
                                        </div>
                                        <ActionForm
                                            action={`/wallet/items/${item.id}`}
                                            method="delete"
                                            confirm={{
                                                title: `Delete ${item.label}?`,
                                                body: 'The stored value is crypto-shredded and cannot be recovered. You can add the credential again later.',
                                                confirmLabel: 'Delete credential',
                                            }}
                                        >
                                            <Button type="submit" variant="ghost" size="sm">
                                                Delete
                                            </Button>
                                        </ActionForm>
                                    </li>
                                ))}
                            </ul>
                        )}

                        <ActionForm
                            action="/wallet/items"
                            resetOnSuccess
                            className="grid items-end gap-3 border-t border-stone-100 pt-4 sm:grid-cols-[minmax(0,1fr)_minmax(0,1.2fr)_auto]"
                        >
                            <div className="flex-1">
                                <Label htmlFor="type">Credential</Label>
                                <Select id="type" name="kind">
                                    {(missingTypes.length > 0 ? missingTypes : types).map((t) => (
                                        <option key={t.type} value={t.type}>
                                            {t.label}
                                        </option>
                                    ))}
                                </Select>
                            </div>
                            <div className="flex-1">
                                <Label htmlFor="value">Value</Label>
                                <Input id="value" name="value" required />
                            </div>
                            <Button type="submit">Save</Button>
                        </ActionForm>
                    </CardContent>
                </Card>

                <ClearanceRecordCard record={clearance} />

                <Card>
                    <CardHeader>
                        <CardTitle>Recruiter discovery</CardTitle>
                    </CardHeader>
                    <CardContent>
                        <p className="mb-4 max-w-3xl text-sm leading-6 text-stone-600">
                            Opt in to let recruiters find you for suitable roles. Only the facts below are shared, as an
                            anonymous match. Your name, contact details, wallet credentials, and documents are never
                            exposed until you respond to a role. Recruvault does not collect identity, right-to-work, or
                            police-check documents.
                        </p>
                        <ActionForm action="/wallet/discovery" method="patch" className="space-y-3">
                            <label className="flex items-center gap-2 text-sm font-medium">
                                <input
                                    type="checkbox"
                                    name="discoverable"
                                    defaultChecked={profile?.discoverable ?? false}
                                />
                                Discoverable by recruiters
                            </label>
                            <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                                <div>
                                    <Label htmlFor="d_clearance">Clearance level</Label>
                                    <Select
                                        id="d_clearance"
                                        name="clearance_level"
                                        defaultValue={profile?.clearanceLevel ?? ''}
                                    >
                                        <option value="">None / prefer not to say</option>
                                        <option value="baseline">Baseline</option>
                                        <option value="nv1">NV1</option>
                                        <option value="nv2">NV2</option>
                                        <option value="pv">Positive Vetting</option>
                                        <option value="tspa">TS-PA</option>
                                    </Select>
                                </div>
                                <div>
                                    <Label htmlFor="d_location">General location</Label>
                                    <Input
                                        id="d_location"
                                        name="location"
                                        defaultValue={profile?.location ?? ''}
                                        placeholder="Canberra, ACT"
                                    />
                                </div>
                            </div>
                            <div>
                                <Label htmlFor="d_skills">Skills (comma-separated)</Label>
                                <Input
                                    id="d_skills"
                                    name="skills"
                                    defaultValue={(profile?.skills ?? []).join(', ')}
                                    placeholder="systems engineering, ISM, AWS"
                                />
                            </div>
                            <Button type="submit">Save discovery profile</Button>
                        </ActionForm>
                    </CardContent>
                </Card>

                <Card>
                    <CardHeader>
                        <CardTitle>Sharing history</CardTitle>
                    </CardHeader>
                    <CardContent>
                        <p className="mb-3 text-sm leading-6 text-stone-600">
                            A shared application is a copy held by that organisation. Marking a share as withdrawn
                            records that you withdrew it; it does not delete the organisation&apos;s copy, which stays
                            until its retention policy deletes it. To have it removed sooner, ask the organisation
                            directly.
                        </p>
                        {shares.length === 0 ? (
                            <p className="text-sm text-stone-500">
                                You haven&apos;t shared anything from your wallet yet.
                            </p>
                        ) : (
                            <ul className="divide-y divide-stone-100">
                                {shares.map(({ id, consentedAt, revoked, orgName, purged, keptUntil }) => (
                                    <li
                                        key={id}
                                        className="flex flex-col justify-between gap-3 py-3 text-sm sm:flex-row sm:items-center"
                                    >
                                        <span className="text-stone-600">
                                            Shared with <span className="font-medium">{orgName}</span> on{' '}
                                            {new Date(consentedAt).toLocaleDateString('en-AU')}
                                            <span className="block text-xs text-stone-500">
                                                {purged
                                                    ? `${orgName} has deleted its copy.`
                                                    : keptUntil
                                                      ? `${orgName} keeps its copy until about ${new Date(keptUntil).toLocaleDateString('en-AU')}, under its retention policy.`
                                                      : `${orgName} keeps its copy until its retention policy deletes it.`}
                                            </span>
                                        </span>
                                        {revoked ? (
                                            <Badge variant="red">withdrawn</Badge>
                                        ) : (
                                            <ActionForm action={`/wallet/shares/${id}`} method="delete">
                                                <Button type="submit" variant="ghost" size="sm">
                                                    Mark as withdrawn
                                                </Button>
                                            </ActionForm>
                                        )}
                                    </li>
                                ))}
                            </ul>
                        )}
                    </CardContent>
                </Card>

                <Card className="border-red-200 bg-red-50/30">
                    <CardHeader>
                        <CardTitle>Delete account</CardTitle>
                    </CardHeader>
                    <CardContent>
                        <p className="mb-3 text-sm text-stone-600">
                            This deletes your Recruvault account: sign-in methods, sessions, API keys, credentials,
                            documents, applications, and your discovery profile. Encryption keys are destroyed first, so
                            stored files are unreadable even before they are removed. You cannot sign in to this account
                            again. Backups made before deletion can still contain ciphertext until they expire. Type{' '}
                            <strong>DELETE</strong> to confirm.
                        </p>
                        <ActionForm action="/account/erase" className="flex flex-col gap-2 sm:flex-row sm:items-center">
                            <Input
                                name="confirm"
                                placeholder="DELETE"
                                className="w-32"
                                aria-label="Type DELETE to confirm"
                            />
                            <Button type="submit" variant="destructive">
                                Delete my account
                            </Button>
                        </ActionForm>
                    </CardContent>
                </Card>
            </div>
        </AppShell>
    );
}
