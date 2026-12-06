/**
 * Explicit API key capabilities. A key never exceeds the caller's live role,
 * and `legacy:full` is only the migration snapshot of keys that already had
 * the creator's full role. New keys cannot be issued with that scope.
 */

export const API_SCOPES = [
    'reports:read',
    'roles:read',
    'roles:write',
    'jd:write',
    'invitations:send',
    'submissions:read',
    'submissions:write',
    'profile:read',
    'profile:write',
    'documents:read',
    'applications:read',
    'match:read',
    'register:read',
    'placements:read',
    'placements:write',
    'references:read',
    'timesheets:read',
    'timesheets:write',
] as const;

export type ApiScope = (typeof API_SCOPES)[number];
export const LEGACY_API_SCOPE = 'legacy:full';

export const ORG_API_SCOPES = [
    'reports:read',
    'roles:read',
    'roles:write',
    'jd:write',
    'invitations:send',
    'submissions:read',
    'submissions:write',
    'match:read',
    'register:read',
    'placements:read',
    'placements:write',
    'references:read',
    'timesheets:read',
] as const satisfies readonly ApiScope[];

export const CANDIDATE_API_SCOPES = [
    'profile:read',
    'profile:write',
    'documents:read',
    'applications:read',
    'timesheets:write',
] as const satisfies readonly ApiScope[];

/**
 * Read-only reporting keys for common agent tasks. They cannot create roles,
 * upload JDs, send invitations, list submissions, or change a profile.
 */
export const REPORTING_SCOPES = ['reports:read', 'roles:read'] as const satisfies readonly ApiScope[];
export const CANDIDATE_READ_SCOPES = [
    'profile:read',
    'documents:read',
    'applications:read',
] as const satisfies readonly ApiScope[];

export const SCOPE_DESCRIPTIONS: Record<ApiScope, string> = {
    'reports:read': 'Read recruiter reports',
    'roles:read': 'List and read roles',
    'roles:write': 'Create roles and change their status',
    'jd:write': 'Upload job descriptions and NDAs',
    'invitations:send': 'Send secure links (outbound email)',
    'submissions:read': 'Export submission metadata',
    'submissions:write': 'Change application status',
    'profile:read': 'Read discovery profile',
    'profile:write': 'Change discovery profile',
    'documents:read': 'Read career-document metadata',
    'applications:read': 'Read applications',
    'match:read': 'Match candidates',
    'register:read': 'Read the automated-decision register',
    'placements:read': 'Read placement compliance records',
    'placements:write': 'Change placement records and margin schedules',
    'references:read': 'Read reference-check status and responses (never referee contact details)',
    'timesheets:read': 'Read timesheet approval status',
    'timesheets:write': 'Enter and submit your own timesheets',
};

export const DEFAULT_KEY_TTL_DAYS = 90;
export const MAX_KEY_TTL_DAYS = 365;
/** Active keys per user (organisation) or per job seeker. */
export const MAX_ACTIVE_KEYS = 10;
/** Active keys across a whole organisation. */
export const MAX_ORG_ACTIVE_KEYS = 50;
/** Creating or rotating a key needs a session this fresh, or the password. */
