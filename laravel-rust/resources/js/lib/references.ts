export type RefereeStatus = 'requested' | 'opened' | 'verified' | 'responded' | 'declined' | 'withdrawn' | 'expired';

export const REFEREE_STATUS_LABELS: Record<RefereeStatus, string> = {
    requested: 'Requested',
    opened: 'Opened',
    verified: 'Verified',
    responded: 'Responded',
    declined: 'Declined',
    withdrawn: 'Withdrawn',
    expired: 'Expired',
};

export function refereeStatusVariant(status: RefereeStatus): 'default' | 'green' | 'amber' | 'red' | 'blue' {
    switch (status) {
        case 'responded':
            return 'green';
        case 'opened':
        case 'verified':
            return 'blue';
        case 'declined':
        case 'expired':
            return 'red';
        case 'withdrawn':
            return 'default';
        default:
            return 'amber';
    }
}

export const REFERENCE_AUDIT_LABELS: Record<string, string> = {
    'references.requested': 'References requested',
    'referee.nominated': 'Referee nominated by the candidate',
    'referee.withdrawn': 'Referee withdrawn by the candidate',
    'referee.link_sent': 'Secure link emailed to the referee',
    'referee.reminder_sent': 'Reminder emailed to the referee',
    'referee.opened': 'Referee opened the link',
    'referee.verified': 'Referee verified their email',
    'referee.responded': 'Referee responded',
    'referee.declined': 'Referee declined',
};
