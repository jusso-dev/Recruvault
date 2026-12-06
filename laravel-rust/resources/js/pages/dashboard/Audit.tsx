import { Link } from '@inertiajs/react';

import { AppShell, type Shell } from '@/components/app-shell';
import { Badge, ButtonLink, Card, CardContent } from '@/components/ui';

interface AuditEvent {
    id: string;
    seq: number;
    createdAt: string;
    actorType: string;
    action: string;
    targetType: string;
    targetId: string | null;
    ip: string | null;
}

interface Props {
    shell: Shell;
    events: AuditEvent[];
    hasMore: boolean;
    paged: boolean;
    full: boolean;
    integrity: { ok: boolean; brokenAtSeq: number | null };
}

export default function Audit({ shell, events, hasMore, paged, full, integrity }: Props) {
    const oldestSeq = events.length > 0 ? events[events.length - 1].seq : undefined;

    return (
        <AppShell title="Audit trail" shell={shell}>
            <div className="space-y-6">
                <div className="flex items-center justify-between">
                    <h1 className="text-2xl font-bold">Audit trail</h1>
                    <div className="flex items-center gap-2">
                        <Badge variant={integrity.ok ? 'green' : 'red'}>
                            {integrity.ok
                                ? full
                                    ? 'Hash chain intact (full)'
                                    : 'Hash chain intact'
                                : `TAMPERING DETECTED at seq ${integrity.brokenAtSeq}`}
                        </Badge>
                        {!full && (
                            <ButtonLink href="/dashboard/audit?full=1" variant="secondary" size="sm">
                                Full verify
                            </ButtonLink>
                        )}
                    </div>
                </div>
                <p className="text-sm text-stone-500">
                    Append-only and hash-chained. Events reference records by id only, so no PII is ever written to the
                    log, so it survives retention purges as a metadata-only record of handling.
                </p>

                <Card>
                    <CardContent className="overflow-x-auto p-0">
                        <table className="w-full text-sm">
                            <thead className="border-b border-stone-200 text-left text-xs uppercase text-stone-500">
                                <tr>
                                    <th className="px-4 py-2">Seq</th>
                                    <th className="px-4 py-2">When</th>
                                    <th className="px-4 py-2">Actor</th>
                                    <th className="px-4 py-2">Action</th>
                                    <th className="px-4 py-2">Target</th>
                                    <th className="px-4 py-2">IP</th>
                                </tr>
                            </thead>
                            <tbody className="divide-y divide-stone-100">
                                {events.map((e) => (
                                    <tr key={e.id}>
                                        <td className="px-4 py-2 tabular-nums text-stone-400">{e.seq}</td>
                                        <td className="px-4 py-2 whitespace-nowrap">
                                            {new Date(e.createdAt).toLocaleString('en-AU')}
                                        </td>
                                        <td className="px-4 py-2">{e.actorType}</td>
                                        <td className="px-4 py-2 font-medium">{e.action}</td>
                                        <td className="px-4 py-2 text-stone-500">
                                            {e.targetType}
                                            {e.targetId && (
                                                <span className="ml-1 font-mono text-xs">{e.targetId.slice(0, 8)}</span>
                                            )}
                                        </td>
                                        <td className="px-4 py-2 text-stone-400">{e.ip ?? 'Not recorded'}</td>
                                    </tr>
                                ))}
                            </tbody>
                        </table>
                        {events.length === 0 && (
                            <p className="p-6 text-center text-sm text-stone-500">No events yet.</p>
                        )}
                    </CardContent>
                </Card>

                <div className="flex items-center justify-between">
                    {paged ? (
                        <Link href="/dashboard/audit" className="text-sm text-stone-600 hover:underline">
                            ← Newest
                        </Link>
                    ) : (
                        <span />
                    )}
                    {hasMore && oldestSeq !== undefined && (
                        <Link
                            href={`/dashboard/audit?before=${oldestSeq}`}
                            className="text-sm text-stone-600 hover:underline"
                        >
                            Older →
                        </Link>
                    )}
                </div>
            </div>
        </AppShell>
    );
}
