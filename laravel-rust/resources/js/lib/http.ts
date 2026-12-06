import { router } from '@inertiajs/react';

/** The XSRF token Laravel sets as a readable cookie for JavaScript requests. */
function xsrfToken(): string {
    const match = document.cookie.match(/(?:^|; )XSRF-TOKEN=([^;]*)/);
    return match ? decodeURIComponent(match[1]) : '';
}

export class RequestError extends Error {
    constructor(
        message: string,
        readonly status: number,
    ) {
        super(message);
    }
}

/**
 * JSON requests for flows Inertia forms can't drive, such as WebAuthn ceremonies and key forms
 * whose secrets must never be flashed back as old input.
 */
export async function postJson<T = unknown>(url: string, body: unknown = {}): Promise<T> {
    const response = await fetch(url, {
        method: 'POST',
        credentials: 'same-origin',
        headers: {
            Accept: 'application/json',
            'Content-Type': 'application/json',
            'X-Requested-With': 'XMLHttpRequest',
            'X-XSRF-TOKEN': xsrfToken(),
        },
        body: JSON.stringify(body),
    });

    if (response.redirected) {
        router.visit(response.url);
        return undefined as T;
    }

    const text = await response.text();
    const data = text ? JSON.parse(text) : undefined;
    if (!response.ok) {
        const message = data?.message ?? data?.errors?.[Object.keys(data.errors ?? {})[0]]?.[0];
        throw new RequestError(message ?? 'Something went wrong. Please try again.', response.status);
    }

    return data as T;
}

/** Posts a key form and follows the redirect the server answers with. */
export async function submitJson(url: string, body: unknown): Promise<void> {
    const response = await fetch(url, {
        method: 'POST',
        credentials: 'same-origin',
        redirect: 'follow',
        headers: {
            Accept: 'application/json',
            'Content-Type': 'application/json',
            'X-XSRF-TOKEN': xsrfToken(),
        },
        body: JSON.stringify(body),
    });

    if (!response.ok) {
        const data = await response.json().catch(() => undefined);
        throw new RequestError(data?.message ?? 'Something went wrong. Please try again.', response.status);
    }

    router.visit(response.url, { replace: true });
}

export function formObject(form: HTMLFormElement): Record<string, string> {
    const data: Record<string, string> = {};
    new FormData(form).forEach((value, key) => {
        if (typeof value === 'string') data[key] = value;
    });
    return data;
}
