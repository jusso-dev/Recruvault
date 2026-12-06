export interface DecisionNoticeItem {
    name: string;
    whatItDoes: string;
    decisionLabel: string;
    optOut: string;
}

/**
 * "How decisions are made": the automation an organisation has switched on that could affect a
 * person, and the plain statement that a person makes every shortlisting decision (APP 1.7).
 */
export function DecisionNotice({ orgName, automation }: { orgName: string; automation: DecisionNoticeItem[] }) {
    return (
        <details className="rounded-md border border-stone-200 bg-stone-50/70 px-4 py-3 text-sm">
            <summary className="cursor-pointer font-medium text-stone-800 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent">
                How decisions are made
            </summary>
            <div className="mt-3 space-y-3 text-stone-600">
                <p>
                    A person at {orgName} makes every shortlisting decision. Recruvault never automatically shortlists
                    or rejects applicants.
                </p>
                {automation.length === 0 ? (
                    <p>{orgName} has no automated decision-making switched on in Recruvault.</p>
                ) : (
                    <>
                        <p>{orgName} uses this automation, which could affect you:</p>
                        <ul className="space-y-2">
                            {automation.map((item) => (
                                <li key={item.name} className="rounded-md border border-stone-200 bg-white p-3">
                                    <p className="font-medium text-stone-900">{item.name}</p>
                                    <p className="mt-0.5 text-xs text-stone-500">{item.decisionLabel}</p>
                                    <p className="mt-1.5 text-xs leading-5">{item.whatItDoes}</p>
                                    <p className="mt-1.5 text-xs leading-5">
                                        <span className="font-medium text-stone-700">Opting out or contesting: </span>
                                        {item.optOut}
                                    </p>
                                </li>
                            ))}
                        </ul>
                    </>
                )}
                <p className="text-xs text-stone-500">
                    To ask about a decision or have a person review it, contact {orgName}. Their privacy policy explains
                    how they use automated decision-making.
                </p>
            </div>
        </details>
    );
}
