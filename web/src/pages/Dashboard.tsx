import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  Activity,
  ArrowDown,
  ArrowRight,
  ArrowUp,
  Check,
  CircleAlert,
  Gauge,
  Globe,
  Pencil,
  Play,
  Radar,
  RefreshCw,
  ShieldAlert,
  ShieldCheck,
  Sparkles,
  Star,
  Wifi,
  X,
  Zap,
} from 'lucide-react';
import { useApp, useLiveRefresh } from '../context';
import type { DashboardSummary, Device } from '../types';
import { errorMessage } from '../api';
import { DeviceIcon, displayName, typeColor, typeLabel } from '../deviceMeta';
import { eventMeta } from '../eventMeta';
import { formatDuration, formatMbps, formatRelative } from '../utils';
import { Badge, CopyButton, EmptyState, ErrorBox, PageHeader, Skeleton, Spinner } from '../components/Common';
import { NetworkPulse } from '../components/NetworkMap';
import { DonutChart, Sparkline } from '../components/Charts';

export function DashboardPage() {
  const { api, navigate, features, toast, cloud } = useApp();
  const [summary, setSummary] = useState<DashboardSummary | null>(null);
  const [devices, setDevices] = useState<Device[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [starting, setStarting] = useState(false);
  const [trusting, setTrusting] = useState<string | null>(null);
  const [editingName, setEditingName] = useState(false);
  const [nameDraft, setNameDraft] = useState('');
  const [savingName, setSavingName] = useState(false);
  const [refreshing, setRefreshing] = useState(false);
  const loadedOnce = useRef(false);

  const load = useCallback(
    async (initial = false) => {
      if (initial) setLoading(true);
      try {
        const [dash, devs] = await Promise.all([
          api<DashboardSummary>('/dashboard'),
          api<Device[]>('/devices'),
        ]);
        setSummary(dash);
        setDevices(devs);
        setError(null);
        loadedOnce.current = true;
      } catch (err) {
        if (!loadedOnce.current) setError(errorMessage(err));
      } finally {
        if (initial) setLoading(false);
      }
    },
    [api],
  );

  useEffect(() => {
    void load(true);
  }, [load]);

  useLiveRefresh(() => void load(false));

  const startScan = async () => {
    setStarting(true);
    try {
      await api('/scans', { method: 'POST', json: {} });
      toast('Scan started', 'success');
      navigate('scans');
    } catch (err) {
      toast(errorMessage(err), 'error');
    } finally {
      setStarting(false);
    }
  };

  const refreshNetwork = async () => {
    setRefreshing(true);
    try {
      await api('/network', { method: 'POST' });
      await load(false);
      toast('Network details refreshed', 'success');
    } catch (err) {
      toast(errorMessage(err), 'error');
    } finally {
      setRefreshing(false);
    }
  };

  const trustDevice = async (id: string) => {
    setTrusting(id);
    try {
      await api(`/devices/${encodeURIComponent(id)}`, { method: 'PATCH', json: { trusted: true } });
      toast('Device marked as trusted', 'success');
      await load(false);
    } catch (err) {
      toast(errorMessage(err), 'error');
    } finally {
      setTrusting(null);
    }
  };

  const openNameEdit = () => {
    setNameDraft(summary?.network_name || '');
    setEditingName(true);
  };

  const saveName = async () => {
    const name = nameDraft.trim();
    if (!name) {
      toast('Network name cannot be empty', 'error');
      return;
    }
    if (name === summary?.network_name) {
      setEditingName(false);
      return;
    }
    setSavingName(true);
    try {
      await api('/settings/general', { method: 'PATCH', json: { network_name: name } });
      setSummary((s) => (s ? { ...s, network_name: name } : s));
      setEditingName(false);
      toast('Network name updated', 'success');
    } catch (err) {
      toast(errorMessage(err), 'error');
    } finally {
      setSavingName(false);
    }
  };

  const greeting = (() => {
    const h = new Date().getHours();
    if (h < 5) return 'Good night';
    if (h < 12) return 'Good morning';
    if (h < 18) return 'Good afternoon';
    return 'Good evening';
  })();

  const typeData = useMemo(() => {
    if (!summary) return [];
    return Object.entries(summary.type_counts)
      .map(([type, value]) => ({ label: typeLabel(type), value, color: typeColor(type), key: type }))
      .sort((a, b) => b.value - a.value);
  }, [summary]);

  const untrustedDevices = useMemo(
    () =>
      devices
        .filter((d) => !d.ignored && d.trusted !== true)
        .sort((a, b) => Number(b.online) - Number(a.online) || b.first_seen - a.first_seen),
    [devices],
  );

  const attention = useMemo(
    () =>
      devices
        .filter((d) => d.online && !d.ignored && d.trusted !== true && !d.favorite)
        .sort((a, b) => b.first_seen - a.first_seen),
    [devices],
  );

  if (loading && !summary) {
    return (
      <div className="page">
        <div className="dash-skeleton">
          <Skeleton height={38} width="42%" />
          <Skeleton height={18} width="60%" />
          <div className="stat-row">
            {[0, 1, 2, 3].map((i) => (
              <Skeleton key={i} height={112} radius={16} />
            ))}
          </div>
          <Skeleton height={360} radius={20} />
          <Skeleton height={220} radius={20} />
        </div>
      </div>
    );
  }

  if (error && !summary) {
    return (
      <div className="page">
        <PageHeader title="Dashboard" subtitle="We could not load your network overview." />
        <ErrorBox message={error} onRetry={() => void load(true)} />
      </div>
    );
  }

  if (!summary) return null;

  const onlinePct = summary.devices_total ? Math.round((summary.devices_online / summary.devices_total) * 100) : 0;
  const running = summary.running_scan;
  const recent = summary.recent_events.slice(0, 6);
  const latestSpeed = summary.latest_speedtest;
  const maxSpeed = latestSpeed ? Math.max(latestSpeed.download_mbps, latestSpeed.upload_mbps, 100) : 100;

  return (
    <div className="page dash-page">
      <PageHeader
        eyebrow={`${greeting} · ${new Date().toLocaleDateString(undefined, { weekday: 'long', month: 'long', day: 'numeric' })}`}
        title={
          editingName ? (
            <span className="name-editor">
              <input
                className="input name-editor-input"
                value={nameDraft}
                maxLength={48}
                autoFocus
                onChange={(e) => setNameDraft(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === 'Enter') void saveName();
                  if (e.key === 'Escape') setEditingName(false);
                }}
                aria-label="Network name"
              />
              <button type="button" className="btn btn-primary btn-sm" onClick={() => void saveName()} disabled={savingName}>
                {savingName ? <Spinner size={14} /> : <Check size={14} />} Save
              </button>
              <button type="button" className="icon-btn" onClick={() => setEditingName(false)} aria-label="Cancel rename">
                <X size={16} />
              </button>
            </span>
          ) : (
            <span className="name-with-edit">
              {summary.network_name}
              <button type="button" className="icon-btn edit-name-btn" onClick={openNameEdit} title="Rename network" aria-label="Rename network">
                <Pencil size={15} />
              </button>
            </span>
          )
        }
        subtitle={
          <>
            Agent on <strong>{summary.hostname}</strong> · v{summary.version}
            {cloud ? ` · viewing through relay as ${cloud.agentName}` : summary.relay.connected ? ' · relay connected' : ' · self-hosted'}
          </>
        }
        actions={
          <>
            <button type="button" className="btn btn-secondary" onClick={() => navigate('speedtest')} disabled={!features.speedtest}>
              <Gauge size={16} /> Speed test
            </button>
            <button type="button" className="btn btn-primary" onClick={() => void startScan()} disabled={starting || !!running}>
              {starting ? <Spinner size={16} /> : <Play size={16} />}
              {running ? 'Scan running' : 'Run scan'}
            </button>
          </>
        }
      />

      {running && (
        <button type="button" className="running-banner" onClick={() => navigate('scans')}>
          <span className="running-banner-icon">
            <Radar size={18} />
          </span>
          <span className="running-banner-text">
            <strong>
              {running.profile_name} scan in progress · {Math.round(running.progress.percent)}%
            </strong>
            <small>{running.progress.message || 'Working through your network…'}</small>
          </span>
          <span className="running-banner-bar">
            <span style={{ width: `${Math.max(running.progress.percent, 2)}%` }} />
          </span>
          <ArrowRight size={16} />
        </button>
      )}

      <div className="stat-row">
        <button type="button" className="stat-card" onClick={() => navigate('devices')}>
          <span className="stat-icon" style={{ color: '#0d9488', background: '#0d94881a' }}>
            <Activity size={19} />
          </span>
          <span className="stat-label">Devices</span>
          <span className="stat-value">{summary.devices_total}</span>
          <span className="stat-sub">
            {summary.devices_online} online · {summary.devices_offline} offline
          </span>
        </button>
        <button type="button" className="stat-card" onClick={() => navigate('devices')}>
          <span className="stat-icon" style={{ color: '#16a34a', background: '#16a34a1a' }}>
            <Wifi size={19} />
          </span>
          <span className="stat-label">Online now</span>
          <span className="stat-value">{onlinePct}%</span>
          <span className="stat-meter">
            <span style={{ width: `${onlinePct}%` }} />
          </span>
        </button>
        <button type="button" className="stat-card" onClick={() => navigate('devices')}>
          <span className="stat-icon" style={{ color: '#6366f1', background: '#6366f11a' }}>
            <Sparkles size={19} />
          </span>
          <span className="stat-label">New this week</span>
          <span className="stat-value">{summary.new_this_week}</span>
          <span className="stat-sub">{summary.favorites} favourite{summary.favorites === 1 ? '' : 's'}</span>
        </button>
        <button type="button" className="stat-card" onClick={() => navigate('devices')}>
          <span className="stat-icon" style={{ color: summary.untrusted ? '#d98a1a' : '#16a34a', background: summary.untrusted ? '#d98a1a1a' : '#16a34a1a' }}>
            {summary.untrusted ? <ShieldAlert size={19} /> : <ShieldCheck size={19} />}
          </span>
          <span className="stat-label">Needs review</span>
          <span className="stat-value">{summary.untrusted}</span>
          <span className="stat-sub">{summary.untrusted ? 'Unrecognised devices' : 'All devices reviewed'}</span>
        </button>
      </div>

      <div className="dash-hero">
        <section className="card pulse-card">
          <div className="card-head">
            <div>
              <h2>Network pulse</h2>
              <p>Every device Lantern knows about, orbiting your agent.</p>
            </div>
            <div className="card-head-actions">
              <Badge tone="success" dot>
                {summary.devices_online} online
              </Badge>
            </div>
          </div>
          {features.dashboard_pulse ? (
            <NetworkPulse
              devices={devices}
              networkName={summary.network_name}
              onlineCount={summary.devices_online}
              onSelect={(id) => navigate('devices', id)}
            />
          ) : (
            <div className="pulse-fallback">
              <div className="pulse-fallback-core">
                <Activity size={22} />
                <strong>{summary.network_name}</strong>
                <span>{summary.devices_online} of {summary.devices_total} devices online</span>
              </div>
              <div className="pulse-fallback-grid">
                {devices.slice(0, 10).map((d) => (
                  <button key={d.id} type="button" className="chip-device" onClick={() => navigate('devices', d.id)}>
                    <DeviceIcon type={d.device_type} customIcon={d.custom_icon} size={15} />
                    {displayName(d)}
                    <span className={`dot ${d.online ? 'dot-online' : 'dot-off'}`} />
                  </button>
                ))}
              </div>
            </div>
          )}
        </section>

        <div className="dash-side">
          <section className="card internet-card">
            <div className="card-head compact">
              <div>
                <h2>Internet &amp; gateway</h2>
                <p>How this network reaches the world.</p>
              </div>
              <button type="button" className="icon-btn" onClick={() => void refreshNetwork()} title="Refresh network details" aria-label="Refresh network details" disabled={refreshing}>
                <RefreshCw size={16} className={refreshing ? 'spin' : undefined} />
              </button>
            </div>
            <div className="net-facts">
              <div className="net-fact">
                <span className="net-fact-icon"><Globe size={16} /></span>
                <div>
                  <small>Public IP</small>
                  <strong className="mono">
                    {summary.public_ip || 'Not detected'}
                    {summary.public_ip && <CopyButton text={summary.public_ip} />}
                  </strong>
                </div>
              </div>
              <div className="net-fact">
                <span className="net-fact-icon"><Wifi size={16} /></span>
                <div>
                  <small>Gateway</small>
                  <strong className="mono">{summary.network.gateway || '—'}</strong>
                </div>
              </div>
              <div className="net-fact">
                <span className="net-fact-icon"><ShieldCheck size={16} /></span>
                <div>
                  <small>NAT behaviour</small>
                  <strong>
                    {summary.stun ? (
                      <Badge tone={summary.stun.nat_type === 'open_internet' ? 'success' : summary.stun.nat_type === 'udp_blocked' ? 'danger' : summary.stun.nat_type === 'unknown' ? 'neutral' : 'info'}>
                        {summary.stun.nat_type.replace(/_/g, ' ')}
                      </Badge>
                    ) : (
                      <span className="muted">Not tested yet</span>
                    )}
                  </strong>
                </div>
              </div>
            </div>
            <div className="card-foot-link">
              <button type="button" className="link-btn" onClick={() => navigate('network')}>
                Network details <ArrowRight size={14} />
              </button>
              <button type="button" className="link-btn" onClick={() => navigate('network', 'nat')}>
                STUN &amp; NAT <ArrowRight size={14} />
              </button>
            </div>
          </section>

          {features.speedtest && (
            <section className="card speed-mini">
              <div className="card-head compact">
                <div>
                  <h2>Connection speed</h2>
                  <p>{latestSpeed ? `${formatRelative(latestSpeed.created_at)} · ${latestSpeed.server}` : 'No test run yet.'}</p>
                </div>
                <Gauge size={17} className="muted-icon" />
              </div>
              {latestSpeed ? (
                <>
                  <div className="speed-mini-row">
                    <div className="speed-metric">
                      <span className="speed-arrow down"><ArrowDown size={15} /></span>
                      <div>
                        <strong>{formatMbps(latestSpeed.download_mbps).replace(' Mbps', '')}</strong>
                        <small>Mbps down</small>
                      </div>
                    </div>
                    <div className="speed-metric">
                      <span className="speed-arrow up"><ArrowUp size={15} /></span>
                      <div>
                        <strong>{formatMbps(latestSpeed.upload_mbps).replace(' Mbps', '')}</strong>
                        <small>Mbps up</small>
                      </div>
                    </div>
                    <div className="speed-metric muted-metric">
                      <div>
                        <strong>{Math.round(latestSpeed.ping_ms)}</strong>
                        <small>ms ping</small>
                      </div>
                    </div>
                  </div>
                  <div className="speed-mini-bar">
                    <span className="down" style={{ width: `${(latestSpeed.download_mbps / maxSpeed) * 100}%` }} />
                    <span className="up" style={{ width: `${(latestSpeed.upload_mbps / maxSpeed) * 100}%` }} />
                  </div>
                </>
              ) : (
                <div className="mini-empty">
                  Check what your line can do. Takes about 15 seconds.
                </div>
              )}
              <div className="card-foot-link">
                <button type="button" className="link-btn" onClick={() => navigate('speedtest')}>
                  {latestSpeed ? 'Run another test' : 'Start a speed test'} <ArrowRight size={14} />
                </button>
                {latestSpeed && (
                  <Sparkline values={[latestSpeed.download_mbps, latestSpeed.upload_mbps]} height={26} width={90} fill={false} color="var(--accent)" />
                )}
              </div>
            </section>
          )}

          <section className="card alerts-mini">
            <div className="alerts-mini-top">
              <span className={`alerts-mini-icon${summary.unread_events ? ' has-alerts' : ''}`}>
                <CircleAlert size={19} />
              </span>
              <div>
                <h2>{summary.unread_events ? `${summary.unread_events} unread alert${summary.unread_events === 1 ? '' : 's'}` : 'No unread alerts'}</h2>
                <p>{summary.unread_events ? 'New devices or status changes need a look.' : 'Everything is quiet on the network.'}</p>
              </div>
            </div>
            <button type="button" className="btn btn-secondary btn-sm btn-block" onClick={() => navigate('activity')}>
              Open activity <ArrowRight size={14} />
            </button>
          </section>
        </div>
      </div>

      <div className="dash-grid">
        <section className="card mix-card">
          <div className="card-head compact">
            <div>
              <h2>Device mix</h2>
              <p>What kinds of things are connected.</p>
            </div>
          </div>
          {typeData.length === 0 ? (
            <div className="mini-empty">Run a scan to start building your device list.</div>
          ) : (
            <div className="mix-body">
              <DonutChart data={typeData} size={158} centerValue={summary.devices_total} />
              <ul className="mix-legend">
                {typeData.slice(0, 7).map((t) => (
                  <li key={t.key}>
                    <span className="legend-swatch" style={{ background: t.color }} />
                    <span className="mix-legend-label">{t.label}</span>
                    <strong>{t.value}</strong>
                  </li>
                ))}
              </ul>
            </div>
          )}
        </section>

        <section className="card events-card">
          <div className="card-head compact">
            <div>
              <h2>Recent activity</h2>
              <p>The latest things that happened.</p>
            </div>
            <button type="button" className="link-btn" onClick={() => navigate('activity')}>
              View all <ArrowRight size={14} />
            </button>
          </div>
          {recent.length === 0 ? (
            <EmptyState icon={<Activity size={22} />} title="Nothing yet" text="Events from scans and devices will appear here." />
          ) : (
            <ul className="event-mini-list">
              {recent.map((ev) => {
                const meta = eventMeta(ev.kind, ev.severity);
                const Icon = meta.icon;
                return (
                  <li key={ev.id}>
                    <button
                      type="button"
                      className="event-mini"
                      onClick={() => (ev.device_id ? navigate('devices', ev.device_id) : navigate('activity'))}
                    >
                      <span className={`event-icon tone-${meta.tone}`}>
                        <Icon size={15} />
                      </span>
                      <span className="event-mini-text">
                        <strong>{ev.title}</strong>
                        <small>{ev.message}</small>
                      </span>
                      <span className="event-mini-time">{formatRelative(ev.created_at)}</span>
                      {!ev.read && <span className="unread-dot" aria-label="Unread" />}
                    </button>
                  </li>
                );
              })}
            </ul>
          )}
        </section>

        <section className="card attention-card">
          <div className="card-head compact">
            <div>
              <h2>Needs a look</h2>
              <p>Unreviewed devices on your network.</p>
            </div>
            {untrustedDevices.length > 0 && (
              <button type="button" className="link-btn" onClick={() => navigate('devices')}>
                All devices <ArrowRight size={14} />
              </button>
            )}
          </div>
          {attention.length === 0 ? (
            <div className="attention-clear">
              <span className="attention-clear-icon"><ShieldCheck size={22} /></span>
              <strong>{untrustedDevices.length === 0 ? 'All clear' : 'No online devices need review'}</strong>
              <p>
                {untrustedDevices.length === 0
                  ? 'Every device is either trusted or ignored. Nice.'
                  : 'Unreviewed devices are currently offline.'}
              </p>
            </div>
          ) : (
            <ul className="attention-list">
              {attention.slice(0, 4).map((d) => {
                const color = d.custom_color || typeColor(d.device_type);
                return (
                  <li key={d.id}>
                    <button type="button" className="attention-device" onClick={() => navigate('devices', d.id)}>
                      <span className="device-glyph sm" style={{ color, background: `${color}1f` }}>
                        <DeviceIcon type={d.device_type} customIcon={d.custom_icon} size={17} />
                      </span>
                      <span className="attention-text">
                        <strong>{displayName(d)}</strong>
                        <small>
                          {d.ip || 'no IP'} · {d.vendor || `${typeLabel(d.device_type)}${d.is_randomized_mac ? ' · randomized MAC' : ''}`}
                        </small>
                      </span>
                    </button>
                    <button
                      type="button"
                      className="btn btn-secondary btn-xs"
                      onClick={() => void trustDevice(d.id)}
                      disabled={trusting === d.id}
                    >
                      {trusting === d.id ? <Spinner size={12} /> : <ShieldCheck size={13} />} Trust
                    </button>
                  </li>
                );
              })}
            </ul>
          )}
        </section>

        <section className="card quick-card">
          <div className="card-head compact">
            <div>
              <h2>Quick actions</h2>
              <p>Common jobs, one click away.</p>
            </div>
          </div>
          <div className="quick-grid">
            <button type="button" className="quick-action" onClick={() => void startScan()} disabled={starting || !!running}>
              <span style={{ color: '#0d9488', background: '#0d94881a' }}><Radar size={18} /></span>
              <strong>Run scan</strong>
              <small>Discover devices</small>
            </button>
            {features.tool_ping && (
              <button type="button" className="quick-action" onClick={() => navigate('network', 'tools')}>
                <span style={{ color: '#6366f1', background: '#6366f11a' }}><Activity size={18} /></span>
                <strong>Ping</strong>
                <small>Check reachability</small>
              </button>
            )}
            {features.tool_portscan && (
              <button type="button" className="quick-action" onClick={() => navigate('network', 'tools')}>
                <span style={{ color: '#d98a1a', background: '#d98a1a1a' }}><Zap size={18} /></span>
                <strong>Port scan</strong>
                <small>Find open services</small>
              </button>
            )}
            {features.stun && (
              <button type="button" className="quick-action" onClick={() => navigate('network', 'nat')}>
                <span style={{ color: '#3b82f6', background: '#3b82f61a' }}><Globe size={18} /></span>
                <strong>STUN &amp; NAT</strong>
                <small>Check your router</small>
              </button>
            )}
            {features.speedtest && (
              <button type="button" className="quick-action" onClick={() => navigate('speedtest')}>
                <span style={{ color: '#d6457f', background: '#d6457f1a' }}><Gauge size={18} /></span>
                <strong>Speed test</strong>
                <small>Measure the line</small>
              </button>
            )}
            <button type="button" className="quick-action" onClick={() => navigate('devices')}>
              <span style={{ color: '#8b5cf6', background: '#8b5cf61a' }}><Star size={18} /></span>
              <strong>Favourites</strong>
              <small>Pin important kit</small>
            </button>
          </div>
        </section>
      </div>

      {summary.latest_scan && (
        <div className="dash-last-scan">
          <Radar size={14} />
          Last scan: <strong>{summary.latest_scan.profile_name}</strong> · {formatRelative(summary.latest_scan.finished_at || summary.latest_scan.created_at)} ·{' '}
          {summary.latest_scan.devices_found} found in {formatDuration(
            summary.latest_scan.finished_at && summary.latest_scan.started_at
              ? summary.latest_scan.finished_at - summary.latest_scan.started_at
              : null,
          )}
          <button type="button" className="link-btn" onClick={() => navigate('scans')}>
            Scan history <ArrowRight size={13} />
          </button>
        </div>
      )}
    </div>
  );
}
