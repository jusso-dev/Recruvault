export type TimesheetStatus = 'draft' | 'submitted' | 'queried' | 'approved';

const LABELS: Record<string, string> = {
    draft: 'Draft',
    submitted: 'Awaiting approval',
    queried: 'Queried',
    approved: 'Approved',
    missing: 'Not submitted',
    not_started: 'Not started',
};

export function timesheetStatusLabel(status: string): string {
    return LABELS[status] ?? status;
}

export function timesheetStatusBadge(status: string): 'default' | 'green' | 'amber' | 'red' | 'blue' {
    switch (status) {
        case 'approved':
            return 'green';
        case 'submitted':
            return 'blue';
        case 'queried':
        case 'draft':
            return 'amber';
        case 'missing':
            return 'red';
        default:
            return 'default';
    }
}

export const WEEKDAYS = [
    { value: 1, label: 'Monday' },
    { value: 2, label: 'Tuesday' },
    { value: 3, label: 'Wednesday' },
    { value: 4, label: 'Thursday' },
    { value: 5, label: 'Friday' },
    { value: 6, label: 'Saturday' },
    { value: 7, label: 'Sunday' },
] as const;

export function formatDay(date: string): string {
    return new Date(`${date}T00:00:00`).toLocaleDateString('en-AU', {
        weekday: 'short',
        day: 'numeric',
        month: 'short',
    });
}
