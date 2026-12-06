import { ActionForm } from '@/components/action-form';
import { Button } from '@/components/ui';
import { LinkShell } from '@/layouts/link-shell';

interface Props {
    action: string;
    orgName: string;
    expiresAt: string;
    withdrawn: boolean;
}

export default function Renew({ action, orgName, expiresAt, withdrawn }: Props) {
    const title = `Stay in ${orgName}'s talent pool`;
    return (
        <LinkShell title={title}>
            <h1 className="text-lg font-semibold">{title}</h1>
            {withdrawn ? (
                <p className="mt-2 text-sm text-stone-600">
                    You withdrew this permission, so there is nothing to renew. To be considered again, opt in from
                    Applications in your Recruvault account.
                </p>
            ) : (
                <>
                    <p className="mt-2 text-sm leading-6 text-stone-600">
                        {orgName} can consider you for future roles until{' '}
                        <span className="tnum font-medium text-stone-800">
                            {new Date(expiresAt).toLocaleDateString('en-AU')}
                        </span>
                        . Renew for another 12 months, or do nothing and it lapses on its own. They only ever see the
                        skills, locations, clearance level and availability you chose to share.
                    </p>
                    <ActionForm action={action} className="mt-4">
                        <Button type="submit">Renew for 12 months</Button>
                    </ActionForm>
                    <p className="mt-3 text-xs text-stone-500">To withdraw instead, sign in and open Applications.</p>
                </>
            )}
        </LinkShell>
    );
}
