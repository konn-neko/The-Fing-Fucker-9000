import { createContext, useContext, useEffect, useRef } from 'react';
import type { ApiClient } from './api';
import type { Appearance } from './appearance';
import type { BootstrapInfo, FeatureFlags, LiveEvent } from './types';

export type Page = 'dashboard' | 'devices' | 'scans' | 'network' | 'speedtest' | 'activity' | 'settings' | 'fleet';

export interface Route {
  page: Page;
  sub?: string;
}

export interface LiveState {
  connected: boolean;
  rev: number;
  event: LiveEvent | null;
}

export interface CloudInfo {
  agentId: string;
  agentName: string;
  onBack: () => void;
  onLogout: () => Promise<void> | void;
}

export type ToastKind = 'success' | 'error' | 'info';

export interface AppContextValue {
  mode: 'agent';
  bootstrap: BootstrapInfo;
  features: FeatureFlags;
  api: ApiClient;
  refreshBootstrap: () => Promise<unknown>;
  toast: (message: string, kind?: ToastKind) => void;
  live: LiveState;
  route: Route;
  navigate: (page: Page, sub?: string) => void;
  cloud?: CloudInfo;
  refreshUnread: () => void;
  appearance: Appearance;
  setAppearance: (a: Appearance) => void;
}

export const AppCtx = createContext<AppContextValue | null>(null);

export function useApp(): AppContextValue {
  const ctx = useContext(AppCtx);
  if (!ctx) throw new Error('useApp must be used inside AppCtx.Provider');
  return ctx;
}

export function useApi(): ApiClient {
  return useApp().api;
}

/** For shared components that can render outside the agent app (for example the relay portal). */
export function useOptionalApp(): AppContextValue | null {
  return useContext(AppCtx);
}

/**
 * Re-run a loader whenever a live server event arrives (debounced). The loader
 * is stored in a ref so callers do not need to memoize it.
 */
export function useLiveRefresh(fn: () => void, enabled = true): void {
  const { live } = useApp();
  const ref = useRef(fn);
  ref.current = fn;
  useEffect(() => {
    if (!enabled) return;
    const t = window.setTimeout(() => ref.current(), 500);
    return () => window.clearTimeout(t);
  }, [live.rev, enabled]);
}

export function parseHash(): Route {
  const raw = window.location.hash.replace(/^#\/?/, '');
  const [pageRaw, ...rest] = raw.split('/');
  const page = (pageRaw || 'dashboard') as Page;
  const known: Page[] = ['dashboard', 'devices', 'scans', 'network', 'speedtest', 'activity', 'settings', 'fleet'];
  if (!known.includes(page)) return { page: 'dashboard' };
  const sub = rest.length ? decodeURIComponent(rest.join('/')) : undefined;
  return { page, sub: sub || undefined };
}

export function routeHash(page: Page, sub?: string): string {
  return `#/${page}${sub ? '/' + encodeURIComponent(sub) : ''}`;
}
