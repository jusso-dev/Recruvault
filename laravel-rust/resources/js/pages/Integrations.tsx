import type { ApiKeyRow } from '@/components/api-keys-manager';
import { AppShell, type Shell } from '@/components/app-shell';
import { IntegrationGuide } from '@/components/integration-guide';

export default function Integrations({
    shell,
    audience,
    appUrl,
    keys,
}: {
    shell: Shell;
    audience: 'recruiter' | 'candidate';
    appUrl: string;
    keys: ApiKeyRow[];
}) {
    return (
        <AppShell title="API & MCP" shell={shell}>
            <IntegrationGuide audience={audience} appUrl={appUrl} keys={keys} />
        </AppShell>
    );
}
