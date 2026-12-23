import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  CheckCircle2,
  CloudOff,
  Info,
  RefreshCw,
  TriangleAlert,
  X,
} from 'lucide-react';
import {
  applyAppearance,
  loadAppearance,
  saveAppearance,
  type Appearance,
} from './appearance';
import { ApiError, errorMessage, makeApi, wsUrl, type ApiTarget } from './api';
import {
  AppCtx,
  parseHash,
  routeHash,
  type AppContextValue,
  type CloudInfo,
  type LiveState,
  type Route,
  type ToastKind,
} from './context';
import type { BootstrapInfo, EventRecord, LiveEvent, SystemMeta } from './types';
import { AuthScreen } from './components/Auth';
import { Shell } from './components/Shell';
import { CommandPalette } from './components/CommandPalette';
import { BrandMark } from './components/BrandMark';
import { Spinner } from './components/Common';
import { DashboardPage } from './pages/Dashboard';
import { DevicesPage } from './pages/Devices';
import { ScanCenterPage } from './pages/ScanCenter';
import { NetworkPage } from './pages/Network';
import { SpeedTestPage } from './pages/SpeedTest';
import { ActivityPage } from './pages/Activity';
import { SettingsPage } from './pages/Settings';
import { CloudPortal, type AgentRef } from './pages/CloudPortal';

const AGENT_KEY = 'lantern.cloud.agent.v1';
const DIRECT_TARGET: ApiTarget = { mode: 'agent' };

interface ToastItem {
  id: number;
  message: string;
  kind: ToastKind;
}

function readStoredAgent(): AgentRef | null {
  try {
    const raw = localStorage.getItem(AGENT_KEY);
    if (!raw) return null;
    const p = JSON.parse(raw) as Partial<AgentRef>;
    if (p && typeof p.id === 'string' && typeof p.name === 'string') return { id: p.id, name: p.name };
  } catch {
    // Ignore corrupt storage.
  }
  return null;
}

function ToastHost({ toasts, onDismiss }: { toasts: ToastItem[]; onDismiss: (id: number) => void }) {
  if (!toasts.length) return null;
  return (
    <div className="toast-host" aria-live="polite" aria-atomic="false">
      {toasts.map((t) => {
        const Icon = t.kind === 'success' ? CheckCircle2 : t.kind === 'error' ? TriangleAlert : Info;
        return (
          <div key={t.id} className={`toast toast-${t.kind}`} role={t.kind === 'error' ? 'alert' : 'status'}>
            <Icon size={17} />
            <span className="toast-text">{t.message}</span>
            <button type="button" className="toast-close" onClick={() => onDismiss(t.id)} aria-label="Dismiss notification">
              <X size={14} />
            </button>
          </div>
        );
      })}
    </div>
  );
}

// ===========================================================================
// Agent app (self-hosted directly, or proxied through the relay)
// ===========================================================================

function AgentApp({
  bootstrap,
  refreshBootstrap,
  appearance,
  setAppearance,
  cloud,
  target,
}: {
  bootstrap: BootstrapInfo;
  refreshBootstrap: () => Promise<unknown>;
  appearance: Appearance;
  setAppearance: (a: Appearance) => void;
  cloud?: CloudInfo;
  target: ApiTarget;
}) {
  const targetKey = target.mode === 'relay' ? `relay:${target.agentId}` : 'direct';
  // eslint-disable-next-line react-hooks/exhaustive-deps
  const api = useMemo(() => makeApi(target), [targetKey]);

  const [route, setRoute] = useState<Route>(() => parseHash());
  useEffect(() => {
    const onHash = () => setRoute(parseHash());
    window.addEventListener('hashchange', onHash);
    return () => window.removeEventListener('hashchange', onHash);
  }, []);

  const navigate = useCallback((page: Route['page'], sub?: string) => {
    const next = routeHash(page, sub);
    if (window.location.hash === next) setRoute(parseHash());
    else window.location.hash = next;
  }, []);

  const contentRef = useRef<HTMLElement>(null);
  useEffect(() => {
    contentRef.current?.scrollTo({ top: 0, behavior: 'auto' });
  }, [route.page]);

  // ---- Toasts ----
  const [toasts, setToasts] = useState<ToastItem[]>([]);
  const toastSeq = useRef(0);
  const dismissToast = useCallback((id: number) => {
    setToasts((list) => list.filter((t) => t.id !== id));
  }, []);
  const toast = useCallback(
    (message: string, kind: ToastKind = 'info') => {
      const id = ++toastSeq.current;
      setToasts((list) => [...list.slice(-3), { id, message, kind }]);
      window.setTimeout(() => dismissToast(id), kind === 'error' ? 6500 : 4200);
    },
    [dismissToast],
  );

  // ---- Live WebSocket with automatic reconnect ----
  const [live, setLive] = useState<LiveState>({ connected: false, rev: 0, event: null });
  const seenNotifications = useRef<Set<string>>(new Set());
  const socketUrl = wsUrl(target);

  useEffect(() => {
    let stopped = false;
    let ws: WebSocket | null = null;
    let reconnectTimer: number | undefined;
    let pingTimer: number | undefined;

    const connect = () => {
      if (stopped) return;
      try {
        ws = new WebSocket(socketUrl);
      } catch {
        reconnectTimer = window.setTimeout(connect, 3000);
        return;
      }
      ws.onopen = () => {
        if (stopped) return;
        setLive((p) => ({ ...p, connected: true, rev: p.rev + 1 }));
        window.clearInterval(pingTimer);
        pingTimer = window.setInterval(() => {
          if (ws && ws.readyState === WebSocket.OPEN) ws.send('ping');
        }, 25000);
      };
      ws.onmessage = (e) => {
        if (stopped) return;
        let msg: LiveEvent;
        try {
          msg = JSON.parse(String(e.data)) as LiveEvent;
        } catch {
          return;
        }
        if (!msg || typeof msg.kind !== 'string') return;
        if (msg.kind === 'hello' || msg.kind === 'pong') return;
        setLive((p) => ({ connected: p.connected, rev: p.rev + 1, event: msg }));
        if (msg.kind === 'resync') return;
        const data = msg.data as Record<string, unknown> | null;
        if (!data || typeof data !== 'object') return;
        if (msg.kind === 'event.created') {
          const ev = data as unknown as EventRecord;
          if (!ev.read && (ev.severity === 'warning' || ev.severity === 'critical') && ev.id) {
            const key = `ev:${ev.id}`;
            if (!seenNotifications.current.has(key)) {
              seenNotifications.current.add(key);
              toast(`${ev.title}: ${ev.message}`, ev.severity === 'critical' ? 'error' : 'info');
            }
          }
        } else if (msg.kind === 'scan.updated') {
          const status = String(data.status || '');
          const id = String(data.id || '');
          if (id && (status === 'done' || status === 'failed')) {
            const key = `scan:${id}:${status}`;
            if (!seenNotifications.current.has(key)) {
              seenNotifications.current.add(key);
              if (status === 'done') {
                const found = Number(data.devices_found || 0);
                toast(`${String(data.profile_name || 'Scan')} complete · ${found} device${found === 1 ? '' : 's'} found`, 'success');
              } else {
                toast(`${String(data.profile_name || 'Scan')} failed: ${String(data.error || 'unknown error')}`, 'error');
              }
            }
          }
        }
      };
      ws.onclose = () => {
        window.clearInterval(pingTimer);
        setLive((p) => ({ ...p, connected: false }));
        if (!stopped) reconnectTimer = window.setTimeout(connect, 2500);
      };
      ws.onerror = () => {
        try {
          ws?.close();
        } catch {
          // close handler schedules the reconnect
        }
      };
    };

    connect();
    return () => {
      stopped = true;
      window.clearTimeout(reconnectTimer);
      window.clearInterval(pingTimer);
      if (ws) {
        ws.onclose = null;
        ws.onerror = null;
        try {
          ws.close();
        } catch {
          // already closed
        }
      }
    };
  }, [socketUrl, toast]);

  // ---- Unread alert count for sidebar / bell ----
  const [unread, setUnread] = useState(0);
  const refreshUnread = useCallback(() => {
    api<EventRecord[]>('/events?limit=100&unread=true')
      .then((list) => setUnread(list.length))
      .catch(() => {});
  }, [api]);
  useEffect(() => {
    void refreshUnread();
  }, [refreshUnread, targetKey]);
  useEffect(() => {
    const t = window.setTimeout(() => refreshUnread(), 450);
    return () => window.clearTimeout(t);
  }, [live.rev, refreshUnread]);

  // ---- Command palette shortcut ----
  const [paletteOpen, setPaletteOpen] = useState(false);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'k') {
        e.preventDefault();
        setPaletteOpen((v) => !v);
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, []);

  // Leaving a cloud agent closes the palette too.
  useEffect(() => {
    setPaletteOpen(false);
  }, [targetKey]);

  const ctx = useMemo<AppContextValue>(
    () => ({
      mode: 'agent',
      bootstrap,
      features: bootstrap.features,
      api,
      refreshBootstrap,
      toast,
      live,
      route,
      navigate,
      cloud,
      refreshUnread,
      appearance,
      setAppearance,
    }),
    [bootstrap, api, refreshBootstrap, toast, live, route, navigate, cloud, refreshUnread, appearance, setAppearance],
  );

  let page: React.ReactNode;
  switch (route.page) {
    case 'devices':
      page = <DevicesPage />;
      break;
    case 'scans':
      page = <ScanCenterPage />;
      break;
    case 'network':
      page = <NetworkPage />;
      break;
    case 'speedtest':
      page = <SpeedTestPage />;
      break;
    case 'activity':
      page = <ActivityPage />;
      break;
    case 'settings':
      page = <SettingsPage />;
      break;
    case 'dashboard':
    default:
      page = <DashboardPage />;
      break;
  }

  return (
    <AppCtx.Provider value={ctx}>
      <Shell unread={unread} onOpenPalette={() => setPaletteOpen(true)}>
        <div ref={contentRef as never} className="content-scroll">
          {page}
        </div>
      </Shell>
      <CommandPalette open={paletteOpen} onClose={() => setPaletteOpen(false)} />
      <ToastHost toasts={toasts} onDismiss={dismissToast} />
    </AppCtx.Provider>
  );
}

// ===========================================================================
// Cloud agent view (loads agent metadata through the relay, then shows AgentApp)
// ===========================================================================

function CloudAgentView({
  agentRef,
  bootstrap,
  refreshTop,
  onBack,
  appearance,
  setAppearance,
}: {
  agentRef: AgentRef;
  bootstrap: BootstrapInfo;
  refreshTop: () => Promise<unknown>;
  onBack: () => void;
  appearance: Appearance;
  setAppearance: (a: Appearance) => void;
}) {
  const target = useMemo<ApiTarget>(() => ({ mode: 'relay', agentId: agentRef.id }), [agentRef.id]);
  const api = useMemo(() => makeApi(target), [target]);
  const [meta, setMeta] = useState<SystemMeta | null>(null);
  const [opening, setOpening] = useState(true);
  const [failure, setFailure] = useState<{ title: string; text: string; offline: boolean } | null>(null);

  const loadMeta = useCallback(
    async (silent = false) => {
      if (!silent) setOpening(true);
      try {
        const m = await api<SystemMeta>('/system/meta');
        setMeta(m);
        setFailure(null);
      } catch (err) {
        if (err instanceof ApiError && err.status === 401) return;
        const offline = err instanceof ApiError && (err.status === 503 || err.status === 502 || err.status === 504);
        const gone = err instanceof ApiError && err.status === 404;
        setFailure({
          title: gone ? 'Agent not found' : offline ? 'Agent is offline' : 'Could not open this agent',
          text: gone
            ? 'This agent was removed from the relay, or the link is out of date.'
            : offline
              ? 'The relay has no live tunnel to this agent right now. Make sure Lantern is running on that machine and has relay enabled — it reconnects automatically.'
              : errorMessage(err),
          offline,
        });
      } finally {
        setOpening(false);
      }
    },
    [api],
  );

  useEffect(() => {
    setMeta(null);
    setFailure(null);
    void loadMeta();
  }, [loadMeta]);

  // While offline, quietly retry so the view opens by itself when the agent returns.
  useEffect(() => {
    if (!failure?.offline) return;
    const t = window.setInterval(() => void loadMeta(true), 5000);
    return () => window.clearInterval(t);
  }, [failure?.offline, loadMeta]);

  const refreshMeta = useCallback(async () => {
    const m = await api<SystemMeta>('/system/meta');
    setMeta(m);
  }, [api]);

  const cloud = useMemo<CloudInfo>(
    () => ({
      agentId: agentRef.id,
      agentName: agentRef.name,
      onBack,
      onLogout: async () => {
        try {
          await fetch('/api/auth/logout', { method: 'POST', credentials: 'same-origin' });
        } catch {
          // Refresh shows the real session state either way.
        }
        onBack();
        await refreshTop().catch(() => {});
      },
    }),
    [agentRef.id, agentRef.name, onBack, refreshTop],
  );

  const pseudoBootstrap = useMemo<BootstrapInfo | null>(() => {
    if (!meta) return null;
    return {
      mode: 'agent',
      app_name: 'Lantern',
      version: meta.version,
      auth_enabled: true,
      auth_disabled: false,
      needs_setup: false,
      authenticated: true,
      user: bootstrap.user,
      features: meta.features,
    };
  }, [meta, bootstrap.user]);

  if (meta && pseudoBootstrap) {
    return (
      <AgentApp
        bootstrap={pseudoBootstrap}
        refreshBootstrap={refreshMeta}
        appearance={appearance}
        setAppearance={setAppearance}
        cloud={cloud}
        target={target}
      />
    );
  }

  return (
    <div className="cloud-open-screen">
      {opening ? (
        <>
          <BrandMark size={50} />
          <h1>Opening {agentRef.name}</h1>
          <p className="cloud-open-text">
            <Spinner size={16} /> Establishing the relay tunnel…
          </p>
          <button type="button" className="btn btn-ghost" onClick={onBack}>Cancel and go back to fleet</button>
        </>
      ) : (
        <div className="card cloud-open-card">
          <span className="cloud-open-icon"><CloudOff size={26} /></span>
          <h1>{failure?.title || 'Could not open this agent'}</h1>
          <p>{failure?.text || 'Something went wrong while opening the tunnel.'}</p>
          <div className="cloud-open-actions">
            <button type="button" className="btn btn-primary" onClick={() => void loadMeta()}>
              <RefreshCw size={15} /> Try again
            </button>
            <button type="button" className="btn btn-secondary" onClick={onBack}>
              Back to fleet
            </button>
          </div>
          {failure?.offline && <span className="section-hint">Retrying automatically every 5 seconds…</span>}
        </div>
      )}
    </div>
  );
}

// ===========================================================================
// Root
// ===========================================================================

export default function App() {
  const [appearance, setAppearanceState] = useState<Appearance>(() => loadAppearance());
  const setAppearance = useCallback((a: Appearance) => {
    setAppearanceState(a);
    saveAppearance(a);
  }, []);

  useEffect(() => {
    applyAppearance(appearance);
  }, [appearance]);

  // Re-apply when the OS switches between light and dark while "System" is selected.
  useEffect(() => {
    if (appearance.theme !== 'system' || !window.matchMedia) return;
    const mq = window.matchMedia('(prefers-color-scheme: dark)');
    const onChange = () => applyAppearance(appearance);
    mq.addEventListener?.('change', onChange);
    return () => mq.removeEventListener?.('change', onChange);
  }, [appearance]);

  const [bootstrap, setBootstrap] = useState<BootstrapInfo | null>(null);
  const [bootError, setBootError] = useState<string | null>(null);
  const [booting, setBooting] = useState(true);

  const refreshBootstrap = useCallback(async () => {
    let res: Response;
    try {
      res = await fetch('/api/system/bootstrap', { credentials: 'same-origin', headers: { Accept: 'application/json' } });
    } catch {
      throw new Error('Cannot reach the server. Check that Lantern is running.');
    }
    if (!res.ok) throw new Error(`The server answered with HTTP ${res.status}.`);
    const data = (await res.json()) as BootstrapInfo;
    setBootstrap(data);
    setBootError(null);
    return data;
  }, []);

  const boot = useCallback(async () => {
    setBooting(true);
    try {
      await refreshBootstrap();
    } catch (err) {
      setBootError(errorMessage(err));
    } finally {
      setBooting(false);
    }
  }, [refreshBootstrap]);

  useEffect(() => {
    void boot();
  }, [boot]);

  useEffect(() => {
    const onUnauthorized = () => {
      refreshBootstrap().catch(() => {});
    };
    window.addEventListener('lantern:unauthorized', onUnauthorized);
    return () => window.removeEventListener('lantern:unauthorized', onUnauthorized);
  }, [refreshBootstrap]);

  const [selectedAgent, setSelectedAgent] = useState<AgentRef | null>(() => readStoredAgent());

  const openAgent = useCallback((a: AgentRef) => {
    setSelectedAgent(a);
    try {
      localStorage.setItem(AGENT_KEY, JSON.stringify(a));
    } catch {
      // Storage may be unavailable; the selection still works for this session.
    }
  }, []);

  const backToFleet = useCallback(() => {
    setSelectedAgent(null);
    try {
      localStorage.removeItem(AGENT_KEY);
    } catch {
      // ignore
    }
  }, []);

  if (booting && !bootstrap) {
    return (
      <div className="boot-screen">
        <BrandMark size={56} />
        <div className="boot-title">Lantern</div>
        <div className="boot-sub"><Spinner size={16} /> Starting the interface…</div>
      </div>
    );
  }

  if (!bootstrap) {
    return (
      <div className="boot-screen">
        <BrandMark size={56} />
        <div className="card boot-error-card">
          <TriangleAlert size={22} />
          <h1>Cannot reach Lantern</h1>
          <p>{bootError || 'The server did not answer.'}</p>
          <button type="button" className="btn btn-primary" onClick={() => void boot()}>
            <RefreshCw size={15} /> Try again
          </button>
        </div>
      </div>
    );
  }

  if (!bootstrap.authenticated) {
    return <AuthScreen bootstrap={bootstrap} onDone={() => refreshBootstrap().then(() => undefined)} />;
  }

  if (bootstrap.mode === 'relay') {
    if (selectedAgent) {
      return (
        <CloudAgentView
          agentRef={selectedAgent}
          bootstrap={bootstrap}
          refreshTop={refreshBootstrap}
          onBack={backToFleet}
          appearance={appearance}
          setAppearance={setAppearance}
        />
      );
    }
    return (
      <CloudPortal
        bootstrap={bootstrap}
        refreshBootstrap={refreshBootstrap}
        appearance={appearance}
        setAppearance={setAppearance}
        onOpenAgent={openAgent}
      />
    );
  }

  return (
    <AgentApp
      bootstrap={bootstrap}
      refreshBootstrap={refreshBootstrap}
      appearance={appearance}
      setAppearance={setAppearance}
      target={DIRECT_TARGET}
    />
  );
}
