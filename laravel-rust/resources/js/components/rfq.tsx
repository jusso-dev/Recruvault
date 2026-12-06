import { AlarmClock, CircleAlert, Clock, Plus, Trash2 } from 'lucide-react';
import { useState } from 'react';

import { Badge, Button, Input, Label, Select, Textarea } from '@/components/ui';

export interface RfqCountdown {
    closesAt: string;
    label: string;
    closesLabel: string;
    urgency: 'ok' | 'soon' | 'urgent' | 'closed';
    urgencyLabel: string;
}

export interface RfqCriterion {
    id: string;
    text: string;
    wordLimit: number | null;
}

export interface Rfq {
    isRfq: boolean;
    buyerAgency: string | null;
    closesAt: string | null;
    closesOn: string | null;
    closesTime: string | null;
    countdown: RfqCountdown | null;
    maxCandidates: number;
    slotsUsed: number;
    apsLevel: string | null;
    clearance: string | null;
    hoursTerm: string | null;
    criteria: RfqCriterion[];
}

const TONE: Record<RfqCountdown['urgency'], { variant: 'default' | 'amber' | 'red'; icon: typeof Clock }> = {
    ok: { variant: 'default', icon: Clock },
    soon: { variant: 'amber', icon: AlarmClock },
    urgent: { variant: 'red', icon: CircleAlert },
    closed: { variant: 'default', icon: Clock },
};

/** "Closes in 2d 4h (11:59pm AEDT, 9 Dec)". Under 48 hours is amber and under 24 red, with an
 * icon and words so colour is never the only cue. */
export function RfqCountdownBadge({ countdown }: { countdown: RfqCountdown }) {
    const tone = TONE[countdown.urgency];
    const Icon = tone.icon;
    const flagged = countdown.urgency === 'soon' || countdown.urgency === 'urgent';
    return (
        <Badge variant={tone.variant} className="tnum">
            <Icon className="h-3.5 w-3.5" aria-hidden />
            <span>
                {countdown.label} ({countdown.closesLabel})
                {flagged && <span className="font-semibold">: {countdown.urgencyLabel.toLowerCase()}</span>}
            </span>
        </Badge>
    );
}

export function SlotsUsed({ used, max }: { used: number; max: number }) {
    const full = used >= max;
    return (
        <Badge variant={full ? 'amber' : 'default'} className="tnum">
            {used} of {max} slots used{full ? ' (cap reached)' : ''}
        </Badge>
    );
}

export function countWords(text: string) {
    const trimmed = text.trim();
    return trimmed ? trimmed.split(/\s+/).length : 0;
}

interface DraftCriterion {
    key: string;
    id: string | null;
    text: string;
    wordLimit: string;
}

/**
 * The RFQ detail fields. They post as one JSON field named `rfq`, the shape the API takes, so
 * the ordered criteria list needs no indexed form names. Closing time is entered in Canberra time.
 */
export function RfqFields({ initial, apsLevels }: { initial?: Rfq | null; apsLevels: string[] }) {
    const [agency, setAgency] = useState(initial?.buyerAgency ?? '');
    const [closesOn, setClosesOn] = useState(initial?.closesOn ?? '');
    const [closesTime, setClosesTime] = useState(initial?.closesTime ?? '23:59');
    const [maxCandidates, setMaxCandidates] = useState(String(initial?.maxCandidates ?? 1));
    const [apsLevel, setApsLevel] = useState(initial?.apsLevel ?? '');
    const [clearance, setClearance] = useState(initial?.clearance ?? '');
    const [hoursTerm, setHoursTerm] = useState(initial?.hoursTerm ?? '');
    const [criteria, setCriteria] = useState<DraftCriterion[]>(
        (initial?.criteria ?? []).map((c) => ({
            key: c.id,
            id: c.id,
            text: c.text,
            wordLimit: c.wordLimit ? String(c.wordLimit) : '',
        })),
    );

    const payload = JSON.stringify({
        isRfq: true,
        buyerAgency: agency,
        closesOn,
        closesTime,
        maxCandidates: Number(maxCandidates) || 1,
        apsLevel,
        clearance,
        hoursTerm,
        criteria: criteria.map((c) => ({
            id: c.id ?? undefined,
            text: c.text,
            wordLimit: c.wordLimit ? Number(c.wordLimit) : null,
        })),
    });

    const update = (key: string, patch: Partial<DraftCriterion>) =>
        setCriteria((list) => list.map((c) => (c.key === key ? { ...c, ...patch } : c)));
    const move = (index: number, by: number) =>
        setCriteria((list) => {
            const next = [...list];
            const [item] = next.splice(index, 1);
            next.splice(index + by, 0, item);
            return next;
        });

    return (
        <div className="space-y-4">
            <input type="hidden" name="rfq" value={payload} />
            <div className="grid gap-3 sm:grid-cols-2">
                <div>
                    <Label htmlFor="rfqAgency">Buyer agency</Label>
                    <Input id="rfqAgency" value={agency} onChange={(e) => setAgency(e.target.value)} />
                </div>
                <div>
                    <Label htmlFor="rfqMax">Candidates per seller</Label>
                    <Input
                        id="rfqMax"
                        type="number"
                        min={1}
                        max={20}
                        value={maxCandidates}
                        onChange={(e) => setMaxCandidates(e.target.value)}
                    />
                </div>
                <div>
                    <Label htmlFor="rfqClosesOn">Closing date (Canberra time)</Label>
                    <Input
                        id="rfqClosesOn"
                        type="date"
                        value={closesOn}
                        onChange={(e) => setClosesOn(e.target.value)}
                    />
                </div>
                <div>
                    <Label htmlFor="rfqClosesTime">Closing time (Canberra time)</Label>
                    <Input
                        id="rfqClosesTime"
                        type="time"
                        value={closesTime}
                        onChange={(e) => setClosesTime(e.target.value)}
                        aria-describedby="rfqClosesHelp"
                    />
                    <p id="rfqClosesHelp" className="mt-1 text-xs text-stone-500">
                        BuyICT closes at 11:59pm Canberra time unless the RFQ says otherwise.
                    </p>
                </div>
                <div>
                    <Label htmlFor="rfqAps">APS level</Label>
                    <Select id="rfqAps" value={apsLevel} onChange={(e) => setApsLevel(e.target.value)}>
                        <option value="">Not stated</option>
                        {apsLevels.map((level) => (
                            <option key={level} value={level}>
                                {level}
                            </option>
                        ))}
                    </Select>
                </div>
                <div>
                    <Label htmlFor="rfqClearance">Required clearance</Label>
                    <Input
                        id="rfqClearance"
                        value={clearance}
                        placeholder="For example, NV1 or Baseline"
                        onChange={(e) => setClearance(e.target.value)}
                    />
                </div>
            </div>
            <div>
                <Label htmlFor="rfqHours">Hours and contract term</Label>
                <Input
                    id="rfqHours"
                    value={hoursTerm}
                    placeholder="For example, full time, 12 months plus 2 × 12-month extensions"
                    onChange={(e) => setHoursTerm(e.target.value)}
                />
            </div>

            <fieldset className="space-y-3">
                <legend className="text-sm font-medium text-stone-700">Selection criteria</legend>
                {criteria.length === 0 && (
                    <p className="text-xs text-stone-500">Add each criterion in the order the RFQ lists it.</p>
                )}
                <ol className="space-y-3">
                    {criteria.map((c, index) => (
                        <li key={c.key} className="rounded-md border border-stone-200 p-3">
                            <Label htmlFor={`criterion-${c.key}`}>Criterion {index + 1}</Label>
                            <Textarea
                                id={`criterion-${c.key}`}
                                value={c.text}
                                onChange={(e) => update(c.key, { text: e.target.value })}
                            />
                            <div className="mt-2 flex flex-wrap items-end gap-2">
                                <div>
                                    <Label htmlFor={`limit-${c.key}`} className="text-xs">
                                        Word limit (optional)
                                    </Label>
                                    <Input
                                        id={`limit-${c.key}`}
                                        type="number"
                                        min={1}
                                        className="h-8 w-28"
                                        value={c.wordLimit}
                                        onChange={(e) => update(c.key, { wordLimit: e.target.value })}
                                    />
                                </div>
                                <Button
                                    type="button"
                                    variant="ghost"
                                    size="sm"
                                    disabled={index === 0}
                                    onClick={() => move(index, -1)}
                                >
                                    Move up
                                </Button>
                                <Button
                                    type="button"
                                    variant="ghost"
                                    size="sm"
                                    disabled={index === criteria.length - 1}
                                    onClick={() => move(index, 1)}
                                >
                                    Move down
                                </Button>
                                <Button
                                    type="button"
                                    variant="ghost"
                                    size="sm"
                                    onClick={() => setCriteria((list) => list.filter((x) => x.key !== c.key))}
                                >
                                    <Trash2 className="h-3.5 w-3.5" aria-hidden />
                                    Remove
                                </Button>
                            </div>
                        </li>
                    ))}
                </ol>
                <Button
                    type="button"
                    variant="secondary"
                    size="sm"
                    onClick={() =>
                        setCriteria((list) => [
                            ...list,
                            { key: crypto.randomUUID(), id: null, text: '', wordLimit: '' },
                        ])
                    }
                >
                    <Plus className="h-3.5 w-3.5" aria-hidden />
                    Add criterion
                </Button>
            </fieldset>
        </div>
    );
}

export function formatCents(cents: number) {
    return new Intl.NumberFormat('en-AU', { style: 'currency', currency: 'AUD' }).format(cents / 100);
}

export function centsInput(cents: number | null | undefined) {
    return cents == null ? '' : (cents / 100).toFixed(2);
}
