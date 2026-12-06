/** Placement compliance records. Money arrives as integer cents and percentages as basis points. */

export type EngagementType = 'payg_labour_hire' | 'contractor_own_company' | 'contractor_umbrella' | 'permanent';
export type AuState = 'nsw' | 'vic' | 'qld' | 'sa' | 'wa' | 'tas' | 'nt' | 'act';
export type SjspStatus = 'yes' | 'no' | 'unknown';
export type RateUnit = 'hour' | 'day';
export type MarginStepStatus = 'scheduled' | 'applied' | 'overdue';

export const ENGAGEMENT_LABELS: Record<EngagementType, string> = {
    payg_labour_hire: 'PAYG labour hire employee',
    contractor_own_company: 'Contractor via own company (Pty Ltd/ABN)',
    contractor_umbrella: 'Contractor via umbrella or payroll company',
    permanent: 'Permanent placement',
};

export const SJSP_LABELS: Record<SjspStatus, string> = { yes: 'Applies', no: 'Does not apply', unknown: 'Unknown' };

export const STEP_LABELS: Record<MarginStepStatus, string> = {
    scheduled: 'Scheduled',
    applied: 'Applied',
    overdue: 'Overdue',
};

export interface Margin {
    cents: number;
    basisPoints: number;
}

export interface Scheme {
    state: AuState;
    code: string;
    licenceRequired: boolean;
    authority: string;
}

export interface PlacementSummary {
    id: string;
    submissionId: string;
    engagementType: EngagementType | null;
    startDate: string | null;
    endDate: string | null;
    workState: AuState | null;
    labourHireLicence: string | null;
    sjspApplies: SjspStatus;
    sjspOrderRef: string | null;
    rateUnit: RateUnit | null;
    payRateCents: number | null;
    chargeRateCents: number | null;
    margin: Margin | null;
    salaryCents: number | null;
    feeBasisPoints: number | null;
    feeCents: number | null;
    sharedWithCandidateAt: string | null;
}

export interface PlacementAlerts {
    overdueSteps: {
        stepId: string;
        placementId: string;
        roleTitle: string;
        candidate: string | null;
        effectiveOn: string;
        marginBasisPoints: number;
    }[];
    licenceWarnings: {
        placementId: string;
        roleTitle: string;
        candidate: string | null;
        state: AuState;
        problem: 'missing' | 'expired';
    }[];
}

const dollars = new Intl.NumberFormat('en-AU', { style: 'currency', currency: 'AUD' });

export function formatCents(cents: number | null | undefined): string {
    return cents == null ? '—' : dollars.format(cents / 100);
}

export function formatBasisPoints(basisPoints: number | null | undefined): string {
    if (basisPoints == null) return '—';
    return `${(basisPoints / 100).toLocaleString('en-AU', { maximumFractionDigits: 2 })}%`;
}

/** Cents as a form value, e.g. 8550 → "85.50". */
export function centsInput(cents: number | null): string {
    return cents == null ? '' : (cents / 100).toFixed(2);
}

export function basisPointsInput(basisPoints: number | null): string {
    return basisPoints == null ? '' : String(basisPoints / 100);
}

export function formatDate(date: string | null): string {
    if (!date) return '—';
    const [year, month, day] = date.split('-').map(Number);
    return new Date(year, month - 1, day).toLocaleDateString('en-AU', {
        day: 'numeric',
        month: 'short',
        year: 'numeric',
    });
}

export function rateUnitLabel(unit: RateUnit | null): string {
    return unit === 'day' ? 'per day' : unit === 'hour' ? 'per hour' : '';
}
