export type AccountType = 'org' | 'seeker';

export interface AuthUser {
    id: string;
    name: string;
    email: string;
    accountType: AccountType;
    emailVerified: boolean;
}

export interface SharedProps {
    name: string;
    auth: AuthUser | null;
    status: string | null;
    actionError?: string | null;
    [key: string]: unknown;
}

declare module '@inertiajs/core' {
    interface InertiaConfig {
        sharedPageProps: SharedProps;
        flashDataType: { toast?: string; error?: string; apiKey?: string; backupKey?: string };
    }
}
