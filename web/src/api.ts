// Tiny fetch wrapper that works in both self-hosted and relay-proxied modes.

export class ApiError extends Error {
  status: number;
  constructor(status: number, message: string) {
    super(message);
    this.name = 'ApiError';
    this.status = status;
  }
}

export type ApiClient = <T = unknown>(path: string, init?: RequestInit & { json?: unknown }) => Promise<T>;

export interface ApiTarget {
  mode: 'agent' | 'relay';
  agentId?: string;
}

export function apiUrl(target: ApiTarget, path: string): string {
  if (target.mode === 'relay' && target.agentId) {
    return `/api/relay/agents/${encodeURIComponent(target.agentId)}/proxy${path}`;
  }
  return `/api${path}`;
}

export function wsUrl(target: ApiTarget): string {
  const proto = window.location.protocol === 'https:' ? 'wss:' : 'ws:';
  if (target.mode === 'relay' && target.agentId) {
    return `${proto}//${window.location.host}/api/relay/agents/${encodeURIComponent(target.agentId)}/tunnel-ws`;
  }
  return `${proto}//${window.location.host}/api/ws`;
}

export function makeApi(target: ApiTarget): ApiClient {
  return async function api<T = unknown>(path: string, init: RequestInit & { json?: unknown } = {}): Promise<T> {
    const { json, ...rest } = init;
    const headers = new Headers(rest.headers || {});
    if (json !== undefined) {
      headers.set('Content-Type', 'application/json');
    }
    if (!headers.has('Accept')) headers.set('Accept', 'application/json');
    let res: Response;
    try {
      res = await fetch(apiUrl(target, path), {
        ...rest,
        headers,
        credentials: 'same-origin',
        body: json !== undefined ? JSON.stringify(json) : rest.body,
      });
    } catch {
      throw new ApiError(0, 'Cannot reach the server. Check that the agent is running and try again.');
    }
    const contentType = res.headers.get('content-type') || '';
    let payload: unknown = null;
    if (contentType.includes('application/json')) {
      try {
        payload = await res.json();
      } catch {
        payload = null;
      }
    } else {
      const text = await res.text();
      payload = text;
    }
    if (!res.ok) {
      const message =
        payload && typeof payload === 'object' && 'error' in payload
          ? String((payload as { error: unknown }).error)
          : typeof payload === 'string' && payload.trim()
            ? payload.trim().slice(0, 300)
            : `Request failed with HTTP ${res.status}`;
      if (res.status === 401) {
        window.dispatchEvent(new CustomEvent('lantern:unauthorized'));
      }
      throw new ApiError(res.status, message);
    }
    return payload as T;
  };
}

export function errorMessage(err: unknown): string {
  if (err instanceof Error) return err.message;
  return String(err);
}
