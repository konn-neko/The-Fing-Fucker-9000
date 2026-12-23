import { useCallback, useEffect, useMemo, useRef, useState, type FormEvent } from 'react';
import {
  ArrowRight,
  Check,
  Clock,
  Cloud,
  CloudOff,
  Globe,
  Laptop,
  LogOut,
  Monitor,
  Moon,
  Pencil,
  Plus,
  RefreshCw,
  Server,
  ShieldCheck,
  Smartphone,
  Sun,
  Trash2,
  TriangleAlert,
  Wifi,
  type LucideIcon,
} from 'lucide-react';
import type { Appearance } from '../appearance';
import { resolveTheme } from '../appearance';
import { makeApi, errorMessage, type ApiClient } from '../api';
import type { BootstrapInfo, RelayAgent, RelayEnrollResponse } from '../types';
import { cx, formatRelative } from '../utils';
import { Badge, ConfirmDialog, CopyButton, EmptyState, ErrorBox, Field, Modal, Spinner } from '../components/Common';
import { BrandMark } from '../components/BrandMark';

export interface AgentRef {
  id: string;
  name: string;
}

function osIcon(os: string | undefined): LucideIcon {
  switch ((os || '').toLowerCase()) {
    case 'windows':
      return Monitor;
    case 'android':
      return Smartphone;
    default:
      return Server;
  }
}

function osLabel(a: RelayAgent): string {
  const os = a.meta.os || '';
  const names: Record<string, string> = { linux: 'Linux', windows: 'Windows', android: 'Android', darwin: 'macOS' };
  const label = names[os.toLowerCase()] || os || 'Unknown system';
  return a.meta.arch ? `${label} · ${a.meta.arch}` : label;
}

function natTone(nat: string | null | undefined): 'success' | 'info' | 'warning' | 'danger' | 'neutral' {
  switch (nat) {
    case 'open_internet':
      return 'success';
    case 'cone_like':
      return 'info';
    case 'symmetric_like':
      return 'warning';
    case 'udp_blocked':
      return 'danger';
    default:
      return 'neutral';
  }
}

function EnrollModal({
  api,
  onClose,
  onCreated,
}: {
  api: ApiClient;
  onClose: () => void;
  onCreated: () => Promise<void> | void;
}) {
  const [name, setName] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [result, setResult] = useState<RelayEnrollResponse | null>(null);

  const create = async (e: FormEvent) => {
    e.preventDefault();
    setError(null);
    setBusy(true);
    try {
      const res = await api<RelayEnrollResponse>('/relay/agents', { method: 'POST', json: { name: name.trim() } });
      setResult(res);
      await onCreated();
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Modal
      open
      onClose={onClose}
      size="lg"
      title={result ? 'Agent created — save the token' : 'Enroll a new agent'}
      subtitle={
        result
          ? 'The agent will appear in your fleet as soon as it connects through the tunnel.'
          : 'Give the agent a name. You will get a one-time enrollment token and a ready-to-run command.'
      }
      footer={
        result ? (
          <button type="button" className="btn btn-primary" onClick={onClose}>
            <Check size={15} /> Done
          </button>
        ) : (
          <>
            <button type="button" className="btn btn-ghost" onClick={onClose} disabled={busy}>Cancel</button>
            <button type="submit" form="enroll-form" className="btn btn-primary" disabled={busy}>
              {busy ? <Spinner size={15} /> : <Plus size={15} />} Create agent &amp; token
            </button>
          </>
        )
      }
    >
      {result ? (
        <div className="enroll-result">
          <div className="enroll-agent-line">
            <span className="enroll-agent-icon"><Server size={19} /></span>
            <div>
              <strong>{result.agent.name}</strong>
              <small className="mono">Agent ID {result.agent.id}</small>
            </div>
            <Badge tone="neutral">Waiting for agent</Badge>
          </div>

          <div className="token-reveal">
            <div className="token-reveal-head">
              <strong><TriangleAlert size={15} /> Enrollment token — shown once</strong>
            </div>
            <p>Copy this token now. For security the relay stores only its hash and cannot show it again. If you lose it, delete this agent and create another.</p>
            <div className="token-code">
              <code className="mono">{result.token}</code>
              <CopyButton text={result.token} label="Copy token" />
            </div>
          </div>

          <div className="enroll-steps">
            <h3>Connect the agent</h3>
            <div className="enroll-method">
              <span className="enroll-step-num">1</span>
              <div>
                <strong>Run this on the agent machine</strong>
                <p>It saves the relay URL and token locally, then start the agent with <span className="mono">lantern serve</span>.</p>
                <div className="code-block">
                  <code className="mono">{result.enroll_command}</code>
                  <CopyButton text={result.enroll_command} label="Copy command" />
                </div>
              </div>
            </div>
            <div className="enroll-method">
              <span className="enroll-step-num">2</span>
              <div>
                <strong>Or paste the details in the web UI</strong>
                <p>
                  Open the agent’s own dashboard, go to Settings, then Relay. Paste the relay URL and this token, then press “Save &amp; connect”.
                </p>
              </div>
            </div>
            <div className="enroll-method">
              <span className="enroll-step-num">3</span>
              <div>
                <strong>Wait for the tunnel</strong>
                <p>The agent dials out to the relay. Within a few seconds this card turns online and you can open its full dashboard from here — no port forwarding or firewall changes needed.</p>
              </div>
            </div>
          </div>
        </div>
      ) : (
        <form id="enroll-form" onSubmit={create} className="enroll-form">
          {error && <div className="form-error">{error}</div>}
          <Field label="Agent name" htmlFor="enroll-name" hint="A friendly label you will recognise in the fleet, for example “Home Lab” or “Parents’ house”.">
            <input
              id="enroll-name"
              className="input"
              value={name}
              maxLength={64}
              onChange={(e) => setName(e.target.value)}
              placeholder="e.g. Home Lab"
              autoFocus
            />
          </Field>
          <div className="enroll-info">
            <ShieldCheck size={17} />
            <div>
              <strong>How agents connect</strong>
              <p>Each agent opens an outbound WebSocket to this relay and authenticates with its token. The relay forwards the web UI and API through that tunnel, so the agent needs no inbound ports, public IP or router changes.</p>
            </div>
          </div>
        </form>
      )}
    </Modal>
  );
}

export function CloudPortal({
  bootstrap,
  refreshBootstrap,
  appearance,
  setAppearance,
  onOpenAgent,
}: {
  bootstrap: BootstrapInfo;
  refreshBootstrap: () => Promise<unknown>;
  appearance: Appearance;
  setAppearance: (a: Appearance) => void;
  onOpenAgent: (agent: AgentRef) => void;
}) {
  const api = useMemo(() => makeApi({ mode: 'relay' }), []);
  const [agents, setAgents] = useState<RelayAgent[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [refreshing, setRefreshing] = useState(false);
  const [enrollOpen, setEnrollOpen] = useState(false);
  const [renameAgent, setRenameAgent] = useState<RelayAgent | null>(null);
  const [renameValue, setRenameValue] = useState('');
  const [renameBusy, setRenameBusy] = useState(false);
  const [renameError, setRenameError] = useState<string | null>(null);
  const [deleteAgent, setDeleteAgent] = useState<RelayAgent | null>(null);
  const [deleteBusy, setDeleteBusy] = useState(false);
  const loadedOnce = useRef(false);

  const load = useCallback(
    async (initial = false) => {
      if (initial) setLoading(true);
      try {
        const list = await api<RelayAgent[]>('/relay/agents');
        setAgents(list);
        setError(null);
        loadedOnce.current = true;
      } catch (err) {
        if (!loadedOnce.current) setError(errorMessage(err));
      } finally {
        if (initial) setLoading(false);
        setRefreshing(false);
      }
    },
    [api],
  );

  useEffect(() => {
    void load(true);
  }, [load]);

  useEffect(() => {
    const t = window.setInterval(() => void load(false), 4000);
    const onFocus = () => void load(false);
    window.addEventListener('focus', onFocus);
    return () => {
      window.clearInterval(t);
      window.removeEventListener('focus', onFocus);
    };
  }, [load]);

  const refresh = () => {
    setRefreshing(true);
    void load(false);
  };

  const logout = async () => {
    try {
      await fetch('/api/auth/logout', { method: 'POST', credentials: 'same-origin' });
    } catch {
      // Refresh will reveal the real session state.
    }
    await refreshBootstrap().catch(() => {});
  };

  const openRename = (a: RelayAgent) => {
    setRenameAgent(a);
    setRenameValue(a.name);
    setRenameError(null);
  };

  const saveRename = async () => {
    if (!renameAgent) return;
    if (!renameValue.trim()) {
      setRenameError('Name cannot be empty.');
      return;
    }
    setRenameBusy(true);
    setRenameError(null);
    try {
      await api(`/relay/agents/${encodeURIComponent(renameAgent.id)}`, { method: 'PATCH', json: { name: renameValue.trim() } });
      setRenameAgent(null);
      await load(false);
    } catch (err) {
      setRenameError(errorMessage(err));
    } finally {
      setRenameBusy(false);
    }
  };

  const confirmDelete = async () => {
    if (!deleteAgent) return;
    setDeleteBusy(true);
    try {
      await api(`/relay/agents/${encodeURIComponent(deleteAgent.id)}`, { method: 'DELETE' });
      setDeleteAgent(null);
      await load(false);
    } catch (err) {
      setError(errorMessage(err));
      setDeleteAgent(null);
    } finally {
      setDeleteBusy(false);
    }
  };

  const onlineAgents = agents.filter((a) => a.online);
  const knownDevices = agents.reduce((sum, a) => sum + (a.meta.device_count ?? 0), 0);
  const anyDeviceCounts = agents.some((a) => a.meta.device_count != null);
  const user = bootstrap.user;
  const initials = (user?.username || 'A').slice(0, 2).toUpperCase();
  const resolved = resolveTheme(appearance.theme);
  const isDark = resolved !== 'light';

  const sorted = useMemo(
    () =>
      [...agents].sort(
        (a, b) =>
          Number(b.online) - Number(a.online) ||
          (b.connected_at || b.last_seen_at || b.created_at) - (a.connected_at || a.last_seen_at || a.created_at),
      ),
    [agents],
  );

  return (
    <div className="portal-page">
      <header className="portal-topbar">
        <div className="portal-brand">
          <BrandMark size={34} />
          <span className="portal-brand-text">
            <strong>Lantern</strong>
            <small>Relay</small>
          </span>
          <Badge tone="violet">Cloud portal</Badge>
        </div>
        <div className="portal-topbar-right">
          <button type="button" className="icon-btn" onClick={refresh} title="Refresh fleet" aria-label="Refresh fleet">
            <RefreshCw size={17} className={refreshing ? 'spin' : undefined} />
          </button>
          <button
            type="button"
            className="icon-btn"
            onClick={() => setAppearance({ ...appearance, theme: isDark ? 'light' : 'dark' })}
            title={`Switch to ${isDark ? 'light' : 'dark'} theme`}
            aria-label="Toggle theme"
          >
            {isDark ? <Sun size={17} /> : <Moon size={17} />}
          </button>
          <div className="portal-user">
            <span className="avatar">{initials}</span>
            <span className="portal-user-name">{user?.username || 'Admin'}</span>
          </div>
          <button type="button" className="btn btn-secondary btn-sm" onClick={() => void logout()} title="Log out of the relay portal">
            <LogOut size={14} /> Log out
          </button>
        </div>
      </header>

      <main className="portal-main">
        <section className="portal-hero">
          <div className="portal-hero-copy">
            <div className="eyebrow">Fleet overview</div>
            <h1>Your networks, one calm view.</h1>
            <p>
              Agents call home through encrypted outbound tunnels, so there is nothing to port-forward and no inbound firewall rules. Open any online agent to use its full dashboard right here.
            </p>
            <div className="portal-hero-actions">
              <button type="button" className="btn btn-primary btn-lg" onClick={() => setEnrollOpen(true)}>
                <Plus size={17} /> Enroll agent
              </button>
            </div>
          </div>
          <div className="portal-hero-stats">
            <div className="portal-stat">
              <span className="portal-stat-icon"><Server size={18} /></span>
              <small>Agents</small>
              <strong>{loading && agents.length === 0 ? '—' : agents.length}</strong>
            </div>
            <div className="portal-stat">
              <span className="portal-stat-icon online"><Wifi size={18} /></span>
              <small>Online now</small>
              <strong>{loading && agents.length === 0 ? '—' : onlineAgents.length}</strong>
            </div>
            <div className="portal-stat">
              <span className="portal-stat-icon devices"><Globe size={18} /></span>
              <small>Known devices</small>
              <strong>{anyDeviceCounts ? knownDevices : '—'}</strong>
            </div>
          </div>
        </section>

        <section className="fleet-section">
          <div className="fleet-head">
            <div>
              <h2>Agents</h2>
              <p>Fleet status refreshes automatically every few seconds.</p>
            </div>
            {agents.length > 0 && (
              <button type="button" className="btn btn-secondary btn-sm" onClick={() => setEnrollOpen(true)}>
                <Plus size={15} /> Add agent
              </button>
            )}
          </div>

          {loading && agents.length === 0 ? (
            <div className="fleet-loading">
              <Spinner size={20} /> Loading your fleet…
            </div>
          ) : error && agents.length === 0 ? (
            <ErrorBox message={error} onRetry={() => void load(true)} />
          ) : sorted.length === 0 ? (
            <div className="card portal-empty">
              <div className="portal-empty-art" aria-hidden="true">
                <span className="pe-ring r1" />
                <span className="pe-ring r2" />
                <span className="pe-ring r3" />
                <span className="pe-core"><Cloud size={30} /></span>
                <span className="pe-node n1" />
                <span className="pe-node n2" />
                <span className="pe-node n3" />
              </div>
              <EmptyState
                icon={<Cloud size={26} />}
                title="No agents yet"
                text="Enroll your first agent to see its network here. Install Lantern on a Linux or Windows machine, create a token, and the tunnel comes to you."
                action={
                  <button type="button" className="btn btn-primary" onClick={() => setEnrollOpen(true)}>
                    <Plus size={16} /> Enroll your first agent
                  </button>
                }
              />
              <div className="portal-empty-steps">
                <div><span>1</span><strong>Create a token</strong><small>Name the agent and copy its one-time token.</small></div>
                <div><span>2</span><strong>Run one command</strong><small><span className="mono">lantern enroll --relay … --token …</span> on the agent host.</small></div>
                <div><span>3</span><strong>Open it anywhere</strong><small>The agent appears online here within seconds.</small></div>
              </div>
            </div>
          ) : (
            <div className="fleet-grid">
              {sorted.map((a) => {
                const Icon = osIcon(a.meta.os);
                const ips = a.meta.local_ips || [];
                return (
                  <article key={a.id} className={cx('card fleet-card', !a.online && 'is-offline')}>
                    <div className="fleet-card-head">
                      <span className="fleet-icon"><Icon size={22} /></span>
                      <div className="fleet-title">
                        <h3>{a.name}</h3>
                        <p>{a.meta.hostname || 'Waiting for first connection'}</p>
                      </div>
                      <Badge tone={a.online ? 'success' : 'neutral'} dot>
                        {a.online ? 'Online' : 'Offline'}
                      </Badge>
                    </div>

                    <div className="fleet-facts">
                      <div>
                        <span className="fleet-fact-icon"><Laptop size={14} /></span>
                        <div>
                          <small>System</small>
                          <strong>{a.meta.os ? osLabel(a) : 'Unknown'} {a.meta.version ? `· v${a.meta.version}` : ''}</strong>
                        </div>
                      </div>
                      <div>
                        <span className="fleet-fact-icon"><Wifi size={14} /></span>
                        <div>
                          <small>Local address</small>
                          <strong className="mono">{ips.length ? ips.join(', ') : '—'}{a.meta.gateway ? ` · gw ${a.meta.gateway}` : ''}</strong>
                        </div>
                      </div>
                      <div>
                        <span className="fleet-fact-icon"><Globe size={14} /></span>
                        <div>
                          <small>Public path</small>
                          <strong className="mono">
                            {a.meta.public_ip || a.meta.stun_mapped || '—'}
                            {a.meta.nat_type && (
                              <Badge tone={natTone(a.meta.nat_type)}>{a.meta.nat_type.replace(/_/g, ' ')}</Badge>
                            )}
                          </strong>
                        </div>
                      </div>
                      <div>
                        <span className="fleet-fact-icon"><Clock size={14} /></span>
                        <div>
                          <small>{a.online ? 'Connected' : 'Last seen'}</small>
                          <strong>
                            {a.online
                              ? formatRelative(a.connected_at || a.last_seen_at)
                              : a.last_seen_at
                                ? formatRelative(a.last_seen_at)
                                : 'Never'}
                            {a.meta.device_count != null && <> · {a.meta.device_count} device{a.meta.device_count === 1 ? '' : 's'}</>}
                          </strong>
                        </div>
                      </div>
                    </div>

                    <div className="fleet-card-actions">
                      <button
                        type="button"
                        className="btn btn-primary"
                        onClick={() => onOpenAgent({ id: a.id, name: a.name })}
                        disabled={!a.online}
                        title={a.online ? `Open ${a.name} through the tunnel` : 'Agent is offline — start it to reconnect'}
                      >
                        Open dashboard <ArrowRight size={15} />
                      </button>
                      <button type="button" className="icon-btn" onClick={() => openRename(a)} title="Rename agent" aria-label={`Rename ${a.name}`}>
                        <Pencil size={15} />
                      </button>
                      <button type="button" className="icon-btn danger-hover" onClick={() => setDeleteAgent(a)} title="Delete agent" aria-label={`Delete ${a.name}`}>
                        <Trash2 size={15} />
                      </button>
                    </div>
                    {!a.online && (
                      <div className="fleet-offline-note">
                        <CloudOff size={14} />
                        <span>The agent is not connected. Start Lantern on that machine — it will dial home automatically.</span>
                      </div>
                    )}
                  </article>
                );
              })}
            </div>
          )}
        </section>
      </main>

      <footer className="portal-foot">
        <span>Lantern Relay v{bootstrap.version}</span>
        <span>Agents connect outbound over WebSocket · no inbound ports required on agent networks</span>
      </footer>

      {enrollOpen && (
        <EnrollModal api={api} onClose={() => setEnrollOpen(false)} onCreated={() => load(false)} />
      )}

      <Modal
        open={!!renameAgent}
        onClose={() => setRenameAgent(null)}
        title="Rename agent"
        size="sm"
        footer={
          <>
            <button type="button" className="btn btn-ghost" onClick={() => setRenameAgent(null)} disabled={renameBusy}>Cancel</button>
            <button type="button" className="btn btn-primary" onClick={() => void saveRename()} disabled={renameBusy || !renameValue.trim()}>
              {renameBusy && <Spinner size={14} />} Save name
            </button>
          </>
        }
      >
        {renameError && <div className="form-error">{renameError}</div>}
        <Field label="Agent name" htmlFor="rename-agent">
          <input
            id="rename-agent"
            className="input"
            value={renameValue}
            maxLength={64}
            onChange={(e) => setRenameValue(e.target.value)}
            onKeyDown={(e) => e.key === 'Enter' && void saveRename()}
            autoFocus
          />
        </Field>
        <p className="section-hint">This only changes the label shown in the fleet. The agent’s own network name is set in its dashboard settings.</p>
      </Modal>

      <ConfirmDialog
        open={!!deleteAgent}
        title={`Delete agent “${deleteAgent?.name || ''}”?`}
        message="The relay stops accepting this agent’s tunnel and its enrollment token stops working. The agent keeps running locally and its data is not touched. This cannot be undone."
        confirmLabel="Delete agent"
        danger
        busy={deleteBusy}
        onConfirm={() => void confirmDelete()}
        onClose={() => setDeleteAgent(null)}
      />
    </div>
  );
}
