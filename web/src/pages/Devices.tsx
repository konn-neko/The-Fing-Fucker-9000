import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  LayoutGrid,
  List,
  Play,
  Radar,
  Search,
  SearchX,
  SlidersHorizontal,
  Star,
  X,
} from 'lucide-react';
import { useApp, useLiveRefresh } from '../context';
import type { Device } from '../types';
import { errorMessage } from '../api';
import { DeviceIcon, displayName, typeColor, typeLabel } from '../deviceMeta';
import { cx, formatRelative } from '../utils';
import { Badge, EmptyState, ErrorBox, PageHeader, Skeleton, Spinner } from '../components/Common';
import { DeviceDrawer } from './DeviceDrawer';

type StatusFilter = 'all' | 'online' | 'offline' | 'favorites' | 'untrusted' | 'new';
type SortKey = 'last_seen' | 'name' | 'ip' | 'type' | 'first_seen' | 'online';
type ViewMode = 'grid' | 'list';

function ipKey(ip: string | null): number {
  if (!ip) return Number.MAX_SAFE_INTEGER;
  const m = /^(\d+)\.(\d+)\.(\d+)\.(\d+)$/.exec(ip);
  if (!m) return Number.MAX_SAFE_INTEGER;
  return ((+m[1] << 24) >>> 0) + (+m[2] << 16) + (+m[3] << 8) + +m[4];
}

export function DevicesPage() {
  const { api, navigate, route, features, toast } = useApp();
  const [devices, setDevices] = useState<Device[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [search, setSearch] = useState('');
  const [status, setStatus] = useState<StatusFilter>('all');
  const [typeFilter, setTypeFilter] = useState('all');
  const [sort, setSort] = useState<SortKey>('last_seen');
  const [view, setView] = useState<ViewMode>(() => (localStorage.getItem('lantern.devices.view') === 'list' ? 'list' : 'grid'));
  const [starting, setStarting] = useState(false);
  const loadedOnce = useRef(false);

  const load = useCallback(
    async (initial = false) => {
      if (initial) setLoading(true);
      try {
        const list = await api<Device[]>('/devices');
        setDevices(list);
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

  useEffect(() => {
    localStorage.setItem('lantern.devices.view', view);
  }, [view]);

  const selectedId = route.sub;

  const onUpdated = useCallback((u: Device) => {
    setDevices((list) => list.map((d) => (d.id === u.id ? u : d)));
  }, []);

  const onRemoved = useCallback((id: string) => {
    setDevices((list) => list.filter((d) => d.id !== id));
  }, []);

  const toggleFavorite = async (d: Device, e: React.MouseEvent) => {
    e.stopPropagation();
    try {
      const updated = await api<Device>(`/devices/${encodeURIComponent(d.id)}`, {
        method: 'PATCH',
        json: { favorite: !d.favorite },
      });
      onUpdated(updated);
    } catch (err) {
      toast(errorMessage(err), 'error');
    }
  };

  const counts = useMemo(() => {
    const weekAgo = Date.now() - 7 * 86400000;
    return {
      all: devices.length,
      online: devices.filter((d) => d.online).length,
      offline: devices.filter((d) => !d.online).length,
      favorites: devices.filter((d) => d.favorite).length,
      untrusted: devices.filter((d) => !d.ignored && d.trusted !== true).length,
      new: devices.filter((d) => d.first_seen >= weekAgo).length,
    };
  }, [devices]);

  const typeCounts = useMemo(() => {
    const map = new Map<string, number>();
    for (const d of devices) {
      const t = d.type_override || d.device_type || 'unknown';
      map.set(t, (map.get(t) || 0) + 1);
    }
    return [...map.entries()].sort((a, b) => b[1] - a[1]);
  }, [devices]);

  const filtered = useMemo(() => {
    const weekAgo = Date.now() - 7 * 86400000;
    const tokens = search.trim().toLowerCase().split(/\s+/).filter(Boolean);
    const list = devices.filter((d) => {
      if (status === 'online' && !d.online) return false;
      if (status === 'offline' && d.online) return false;
      if (status === 'favorites' && !d.favorite) return false;
      if (status === 'untrusted' && (d.ignored || d.trusted === true)) return false;
      if (status === 'new' && d.first_seen < weekAgo) return false;
      const effectiveType = d.type_override || d.device_type || 'unknown';
      if (typeFilter !== 'all' && effectiveType !== typeFilter) return false;
      if (tokens.length) {
        const hay = [
          displayName(d),
          d.hostname,
          d.ip,
          d.mac,
          d.vendor,
          d.os_guess,
          d.model,
          d.notes,
          d.http_title,
          d.tags.join(' '),
          d.services.map((s) => s.name).join(' '),
          ...d.open_ports.map((p) => `${p.port} ${p.service}`),
        ]
          .filter(Boolean)
          .join(' ')
          .toLowerCase();
        if (!tokens.every((t) => hay.includes(t))) return false;
      }
      return true;
    });
    const sorted = [...list];
    switch (sort) {
      case 'name':
        sorted.sort((a, b) => displayName(a).localeCompare(displayName(b)));
        break;
      case 'ip':
        sorted.sort((a, b) => ipKey(a.ip) - ipKey(b.ip));
        break;
      case 'type':
        sorted.sort(
          (a, b) =>
            (a.type_override || a.device_type).localeCompare(b.type_override || b.device_type) ||
            displayName(a).localeCompare(displayName(b)),
        );
        break;
      case 'first_seen':
        sorted.sort((a, b) => b.first_seen - a.first_seen);
        break;
      case 'online':
        sorted.sort((a, b) => Number(b.online) - Number(a.online) || ipKey(a.ip) - ipKey(b.ip));
        break;
      default:
        sorted.sort((a, b) => b.last_seen - a.last_seen);
    }
    return sorted;
  }, [devices, search, status, typeFilter, sort]);

  const filtersDirty = search.trim() !== '' || status !== 'all' || typeFilter !== 'all';
  const clearFilters = () => {
    setSearch('');
    setStatus('all');
    setTypeFilter('all');
  };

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

  const weekAgo = Date.now() - 7 * 86400000;

  const statusChips: { key: StatusFilter; label: string; count: number }[] = [
    { key: 'all', label: 'All', count: counts.all },
    { key: 'online', label: 'Online', count: counts.online },
    { key: 'offline', label: 'Offline', count: counts.offline },
    { key: 'favorites', label: 'Favourites', count: counts.favorites },
    { key: 'untrusted', label: 'Needs review', count: counts.untrusted },
    { key: 'new', label: 'New this week', count: counts.new },
  ];

  return (
    <div className="page devices-page">
      <PageHeader
        title="Devices"
        subtitle={
          devices.length
            ? `${devices.length} device${devices.length === 1 ? '' : 's'} known · ${counts.online} online now · ${counts.untrusted} need review`
            : 'Everything Lantern has discovered on your network.'
        }
        actions={
          <button type="button" className="btn btn-primary" onClick={() => void startScan()} disabled={starting}>
            {starting ? <Spinner size={16} /> : <Play size={16} />} Run scan
          </button>
        }
      />

      <div className="card filter-bar">
        <div className="filter-row">
          <div className="input-wrap filter-search">
            <Search size={16} className="input-leading" />
            <input
              className="input has-leading has-trailing"
              placeholder="Search name, IP, MAC, vendor, port, tag…"
              value={search}
              onChange={(e) => setSearch(e.target.value)}
              aria-label="Search devices"
              spellCheck={false}
            />
            {search && (
              <button type="button" className="input-icon-btn" onClick={() => setSearch('')} aria-label="Clear search">
                <X size={15} />
              </button>
            )}
          </div>
          <div className="filter-controls">
            <div className="select-wrap">
              <SlidersHorizontal size={14} className="select-icon" />
              <select className="select has-icon" value={typeFilter} onChange={(e) => setTypeFilter(e.target.value)} aria-label="Filter by device type">
                <option value="all">All types</option>
                {typeCounts.map(([type, n]) => (
                  <option key={type} value={type}>
                    {typeLabel(type)} ({n})
                  </option>
                ))}
              </select>
            </div>
            <select className="select" value={sort} onChange={(e) => setSort(e.target.value as SortKey)} aria-label="Sort devices">
              <option value="last_seen">Recently seen</option>
              <option value="online">Online first</option>
              <option value="name">Name A–Z</option>
              <option value="ip">IP address</option>
              <option value="type">Device type</option>
              <option value="first_seen">Newest first</option>
            </select>
            <div className="segmented segmented-icon" role="group" aria-label="Layout">
              <button
                type="button"
                className={cx('segmented-item', view === 'grid' && 'is-active')}
                onClick={() => setView('grid')}
                title="Card view"
                aria-label="Card view"
              >
                <LayoutGrid size={16} />
              </button>
              <button
                type="button"
                className={cx('segmented-item', view === 'list' && 'is-active')}
                onClick={() => setView('list')}
                title="List view"
                aria-label="List view"
              >
                <List size={16} />
              </button>
            </div>
          </div>
        </div>
        <div className="chip-row">
          {statusChips.map((c) => (
            <button
              key={c.key}
              type="button"
              className={cx('filter-chip', status === c.key && 'is-active')}
              onClick={() => setStatus(c.key)}
            >
              {c.label}
              <span>{c.count}</span>
            </button>
          ))}
        </div>
      </div>

      {loading && devices.length === 0 ? (
        <div className="device-grid">
          {[0, 1, 2, 3, 4, 5].map((i) => (
            <Skeleton key={i} height={164} radius={16} />
          ))}
        </div>
      ) : error && devices.length === 0 ? (
        <ErrorBox message={error} onRetry={() => void load(true)} />
      ) : devices.length === 0 ? (
        <div className="card">
          <EmptyState
            icon={<Radar size={26} />}
            title="No devices yet"
            text="Run your first scan to discover the phones, computers, TVs and smart gear on your network. You can set your own scan types and targets in the Scan center."
            action={
              <button type="button" className="btn btn-primary" onClick={() => void startScan()} disabled={starting}>
                {starting ? <Spinner size={16} /> : <Play size={16} />} Run your first scan
              </button>
            }
          />
        </div>
      ) : filtered.length === 0 ? (
        <div className="card">
          <EmptyState
            icon={<SearchX size={26} />}
            title="No devices match these filters"
            text="Try a different search, type or status."
            action={
              <button type="button" className="btn btn-secondary" onClick={clearFilters}>
                Clear filters
              </button>
            }
          />
        </div>
      ) : view === 'grid' ? (
        <div className="device-grid">
          {filtered.map((d) => {
            const effectiveType = d.type_override || d.device_type;
            const color = d.custom_color || typeColor(effectiveType);
            const isNew = d.first_seen >= weekAgo;
            const unreviewed = !d.ignored && d.trusted !== true;
            return (
              <div
                key={d.id}
                role="button"
                tabIndex={0}
                className={cx('device-card', !d.online && 'is-offline', d.ignored && 'is-ignored')}
                onClick={() => navigate('devices', d.id)}
                onKeyDown={(e) => {
                  if (e.key === 'Enter' || e.key === ' ') {
                    e.preventDefault();
                    navigate('devices', d.id);
                  }
                }}
              >
                <div className="device-card-head">
                  <span className="device-glyph" style={{ color, background: `${color}1f`, borderColor: `${color}44` }}>
                    <DeviceIcon type={effectiveType} customIcon={d.custom_icon} size={22} />
                    <span className={`node-status${d.online ? ' is-on' : ''}`} title={d.online ? 'Online' : 'Offline'} />
                  </span>
                  <div className="device-card-title">
                    <h3 title={displayName(d)}>{displayName(d)}</h3>
                    <p title={d.hostname || d.vendor || ''}>
                      {d.name?.trim() && d.hostname ? d.hostname : d.vendor || 'Unknown vendor'}
                    </p>
                  </div>
                  <button
                    type="button"
                    className={cx('star-btn', d.favorite && 'is-on')}
                    onClick={(e) => void toggleFavorite(d, e)}
                    aria-label={d.favorite ? 'Remove from favourites' : 'Add to favourites'}
                    title={d.favorite ? 'Remove from favourites' : 'Add to favourites'}
                  >
                    <Star size={16} fill={d.favorite ? 'currentColor' : 'none'} />
                  </button>
                </div>
                <div className="device-card-meta">
                  <span className="mono">{d.ip || 'No IP yet'}</span>
                  <span className="mono muted">{d.mac || 'No MAC'}</span>
                </div>
                <div className="device-card-foot">
                  <Badge tone="neutral">{typeLabel(effectiveType)}</Badge>
                  {d.open_ports.length > 0 && <Badge tone="info">{d.open_ports.length} port{d.open_ports.length === 1 ? '' : 's'}</Badge>}
                  {d.tags.slice(0, 1).map((t) => (
                    <Badge key={t} tone="violet">{t}</Badge>
                  ))}
                  <span className="device-foot-spacer" />
                  {d.is_gateway && <Badge tone="warning">Gateway</Badge>}
                  {d.is_self && <Badge tone="accent">Agent</Badge>}
                  {isNew && <Badge tone="accent">New</Badge>}
                  {unreviewed && <Badge tone="warning">Review</Badge>}
                  {d.ignored && <Badge tone="neutral">Ignored</Badge>}
                </div>
              </div>
            );
          })}
        </div>
      ) : (
        <div className="card table-card">
          <div className="table-scroll">
            <div className="device-table" role="table" aria-label="Devices">
              <div className="device-row device-row-head" role="row">
                <span>Device</span>
                <span>Type</span>
                <span>IP address</span>
                <span>MAC address</span>
                <span>Vendor</span>
                <span>Status</span>
                <span>Ports</span>
                <span />
              </div>
              {filtered.map((d) => {
                const effectiveType = d.type_override || d.device_type;
                const color = d.custom_color || typeColor(effectiveType);
                return (
                  <div
                    key={d.id}
                    role="row"
                    tabIndex={0}
                    className={cx('device-row', !d.online && 'is-offline')}
                    onClick={() => navigate('devices', d.id)}
                    onKeyDown={(e) => {
                      if (e.key === 'Enter' || e.key === ' ') {
                        e.preventDefault();
                        navigate('devices', d.id);
                      }
                    }}
                  >
                    <span className="device-cell-name">
                      <span className="device-glyph sm" style={{ color, background: `${color}1f` }}>
                        <DeviceIcon type={effectiveType} customIcon={d.custom_icon} size={17} />
                        <span className={`node-status${d.online ? ' is-on' : ''}`} />
                      </span>
                      <span className="device-cell-text">
                        <strong>{displayName(d)}</strong>
                        <small>{d.hostname || d.os_guess || '—'}</small>
                      </span>
                    </span>
                    <span><Badge tone="neutral">{typeLabel(effectiveType)}</Badge></span>
                    <span className="mono">{d.ip || '—'}</span>
                    <span className="mono muted">{d.mac || '—'}</span>
                    <span className="truncate">{d.vendor || 'Unknown'}</span>
                    <span>
                      <Badge tone={d.online ? 'success' : 'neutral'} dot>
                        {d.online ? 'Online' : formatRelative(d.last_seen)}
                      </Badge>
                    </span>
                    <span className="mono">{d.open_ports.length || '—'}</span>
                    <span>
                      <button
                        type="button"
                        className={cx('star-btn', d.favorite && 'is-on')}
                        onClick={(e) => void toggleFavorite(d, e)}
                        aria-label={d.favorite ? 'Remove from favourites' : 'Add to favourites'}
                      >
                        <Star size={15} fill={d.favorite ? 'currentColor' : 'none'} />
                      </button>
                    </span>
                  </div>
                );
              })}
            </div>
          </div>
        </div>
      )}

      {selectedId && (
        <DeviceDrawer
          id={selectedId}
          initial={devices.find((d) => d.id === selectedId)}
          onClose={() => navigate('devices')}
          onUpdated={onUpdated}
          onRemoved={onRemoved}
        />
      )}
      {filtersDirty && filtered.length > 0 && (
        <div className="filter-foot">
          Showing {filtered.length} of {devices.length} devices ·{' '}
          <button type="button" className="link-btn" onClick={clearFilters}>Clear filters</button>
        </div>
      )}
      {features.port_scanning === false && false && <span />}
    </div>
  );
}
