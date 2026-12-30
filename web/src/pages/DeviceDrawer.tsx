import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  Bell,
  Check,
  Clock,
  EyeOff,
  Globe,
  History,
  Info,
  Lock,
  Palette,
  Power,
  RefreshCw,
  ShieldCheck,
  ShieldOff,
  Star,
  Tag,
  Trash2,
  Wifi,
  X,
  Zap,
  Activity,
} from 'lucide-react';
import { useApp, useLiveRefresh } from '../context';
import type { Device, DevicePatch, DeviceUptime, EventRecord } from '../types';
import { errorMessage } from '../api';
import {
  CUSTOM_ICONS,
  DEVICE_COLORS,
  DEVICE_TYPES,
  DeviceIcon,
  displayName,
  typeColor,
  typeLabel,
} from '../deviceMeta';
import { eventMeta } from '../eventMeta';
import { cx, formatDateTime, formatRelative } from '../utils';
import { Badge, ConfirmDialog, Spinner } from '../components/Common';

export function DeviceDrawer({
  id,
  initial,
  onClose,
  onUpdated,
  onRemoved,
}: {
  id: string;
  initial?: Device;
  onClose: () => void;
  onUpdated: (d: Device) => void;
  onRemoved: (id: string) => void;
}) {
  const { api, features, toast, navigate } = useApp();
  const [device, setDevice] = useState<Device | null>(initial ?? null);
  const [loading, setLoading] = useState(!initial);
  const [events, setEvents] = useState<EventRecord[]>([]);
  const [uptime, setUptime] = useState<DeviceUptime | null>(null);
  const [notFound, setNotFound] = useState(false);
  const [nameDraft, setNameDraft] = useState(initial?.name ?? '');
  const [notesDraft, setNotesDraft] = useState(initial?.notes ?? '');
  const [tagInput, setTagInput] = useState('');
  const [busy, setBusy] = useState<string | null>(null);
  const [waking, setWaking] = useState(false);
  const [confirmForget, setConfirmForget] = useState(false);
  const [forgetting, setForgetting] = useState(false);
  const loadedId = useRef<string | null>(null);

  const applyUpdated = useCallback(
    (u: Device) => {
      setDevice(u);
      onUpdated(u);
    },
    [onUpdated],
  );

  const loadEvents = useCallback(async () => {
    try {
      const evs = await api<EventRecord[]>(`/devices/${encodeURIComponent(id)}/events`);
      setEvents(evs);
    } catch {
      // Non-critical: keep whatever event list we already have.
    }
  }, [api, id]);

  const loadUptime = useCallback(async () => {
    try {
      const u = await api<DeviceUptime>(`/devices/${encodeURIComponent(id)}/uptime?days=7`);
      setUptime(u);
    } catch {
      setUptime(null);
    }
  }, [api, id]);

  useEffect(() => {
    let alive = true;
    setDevice(initial ?? null);
    setLoading(!initial);
    setNotFound(false);
    setEvents([]);
    setUptime(null);
    setTagInput('');
    loadedId.current = null;
    if (initial) {
      setNameDraft(initial.name ?? '');
      setNotesDraft(initial.notes ?? '');
    }
    (async () => {
      try {
        const fresh = await api<Device>(`/devices/${encodeURIComponent(id)}`);
        if (!alive) return;
        setDevice(fresh);
        setNameDraft(fresh.name ?? '');
        setNotesDraft(fresh.notes ?? '');
        loadedId.current = fresh.id;
        setLoading(false);
      } catch (err) {
        if (!alive) return;
        if (String((err as { status?: number }).status) === '404') {
          setNotFound(true);
          toast('That device is no longer in your list', 'info');
          onClose();
        } else {
          toast(errorMessage(err), 'error');
          setLoading(false);
        }
      }
    })();
    void loadEvents();
    void loadUptime();
    return () => {
      alive = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [id, api]);

  useLiveRefresh(() => {
    void loadEvents();
    void loadUptime();
  }, !!device);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape' && !confirmForget) onClose();
    };
    window.addEventListener('keydown', onKey);
    const prev = document.body.style.overflow;
    document.body.style.overflow = 'hidden';
    return () => {
      window.removeEventListener('keydown', onKey);
      document.body.style.overflow = prev;
    };
  }, [onClose, confirmForget]);

  const patch = async (p: DevicePatch, busyKey: string, okMsg?: string): Promise<Device | null> => {
    setBusy(busyKey);
    try {
      const updated = await api<Device>(`/devices/${encodeURIComponent(id)}`, { method: 'PATCH', json: p });
      applyUpdated(updated);
      if (okMsg) toast(okMsg, 'success');
      return updated;
    } catch (err) {
      toast(errorMessage(err), 'error');
      return null;
    } finally {
      setBusy(null);
    }
  };

  const saveName = async () => {
    if (!device) return;
    const next = nameDraft.trim();
    if (next === (device.name || '').trim()) {
      setNameDraft(device.name || '');
      return;
    }
    const updated = await patch({ name: next }, 'name');
    if (updated) {
      setNameDraft(updated.name || '');
      toast(next ? 'Name saved' : 'Name reset to discovered name', 'success');
    } else {
      setNameDraft(device.name || '');
    }
  };

  const saveNotes = async () => {
    if (!device) return;
    const updated = await patch({ notes: notesDraft }, 'notes', 'Notes saved');
    if (updated) setNotesDraft(updated.notes);
  };

  const addTag = async (raw: string) => {
    if (!device) return;
    const parts = raw
      .split(',')
      .map((t) => t.trim().slice(0, 24))
      .filter(Boolean);
    if (!parts.length) {
      setTagInput('');
      return;
    }
    const merged = [...device.tags];
    for (const p of parts) {
      if (!merged.some((t) => t.toLowerCase() === p.toLowerCase())) merged.push(p);
    }
    if (merged.length === device.tags.length) {
      setTagInput('');
      return;
    }
    setTagInput('');
    await patch({ tags: merged.slice(0, 16) }, 'tags');
  };

  const removeTag = async (tag: string) => {
    if (!device) return;
    await patch({ tags: device.tags.filter((t) => t !== tag) }, 'tags');
  };

  const wake = async () => {
    setWaking(true);
    try {
      const res = await api<{ ok: boolean; summary: string; output: string }>(
        `/devices/${encodeURIComponent(id)}/wake`,
        { method: 'POST' },
      );
      toast(res.summary, res.ok ? 'success' : 'error');
    } catch (err) {
      toast(errorMessage(err), 'error');
    } finally {
      setWaking(false);
    }
  };

  const forget = async () => {
    setForgetting(true);
    try {
      await api(`/devices/${encodeURIComponent(id)}`, { method: 'DELETE' });
      toast('Device removed from your list', 'success');
      onRemoved(id);
      onClose();
    } catch (err) {
      toast(errorMessage(err), 'error');
      setForgetting(false);
    }
  };

  const typeOptions = useMemo(() => DEVICE_TYPES, []);
  const color = device ? device.custom_color || typeColor(device.type_override || device.device_type) : '#0d9488';
  const glyphType = device ? device.type_override || device.device_type : 'unknown';
  const dirtyNotes = !!device && notesDraft !== device.notes;

  return (
    <>
      <div className="drawer-backdrop" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
        <aside className="drawer" role="dialog" aria-modal="true" aria-label="Device details">
          {loading && !device ? (
            <div className="drawer-loading">
              <Spinner size={22} /> Loading device…
            </div>
          ) : notFound || !device ? (
            <div className="drawer-loading">
              <X size={22} /> Device not found.
              <button type="button" className="btn btn-secondary btn-sm" onClick={onClose}>Close</button>
            </div>
          ) : (
            <>
              <div className="drawer-head">
                <div className="drawer-identity">
                  <span className="device-glyph lg" style={{ color, background: `${color}1f`, borderColor: `${color}55` }}>
                    <DeviceIcon type={glyphType} customIcon={device.custom_icon} size={28} />
                    <span className={`node-status${device.online ? ' is-on' : ''}`} title={device.online ? 'Online' : 'Offline'} />
                  </span>
                  <div className="drawer-title">
                    <h2>
                      {device.name?.trim() || displayName(device)}
                      {device.favorite && <Star size={16} className="favorite-mark" fill="currentColor" />}
                    </h2>
                    <div className="drawer-badges">
                      <Badge tone={device.online ? 'success' : 'neutral'} dot>
                        {device.online ? 'Online' : `Offline · seen ${formatRelative(device.last_seen)}`}
                      </Badge>
                      <Badge tone="neutral">{typeLabel(glyphType)}</Badge>
                      {device.trusted === true && (
                        <Badge tone="success">
                          <ShieldCheck size={12} /> Trusted
                        </Badge>
                      )}
                      {device.trusted !== true && !device.ignored && <Badge tone="warning">Needs review</Badge>}
                      {device.ignored && <Badge tone="neutral">Ignored</Badge>}
                      {device.is_gateway && <Badge tone="violet">Gateway</Badge>}
                      {device.is_self && <Badge tone="accent">This agent</Badge>}
                    </div>
                  </div>
                </div>
                <button type="button" className="icon-btn" onClick={onClose} aria-label="Close device details">
                  <X size={19} />
                </button>
              </div>

              <div className="drawer-actions">
                <button
                  type="button"
                  className={cx('btn btn-sm', device.trusted === true ? 'btn-secondary' : 'btn-primary')}
                  disabled={busy === 'trust'}
                  onClick={() =>
                    void patch(
                      { trusted: device.trusted === true ? null : true },
                      'trust',
                      device.trusted === true ? 'Trust removed' : 'Marked as trusted',
                    )
                  }
                >
                  {busy === 'trust' ? <Spinner size={14} /> : device.trusted === true ? <ShieldOff size={15} /> : <ShieldCheck size={15} />}
                  {device.trusted === true ? 'Remove trust' : 'Trust device'}
                </button>
                <button
                  type="button"
                  className={cx('btn btn-sm btn-secondary', device.favorite && 'is-favorite')}
                  disabled={busy === 'favorite'}
                  onClick={() => void patch({ favorite: !device.favorite }, 'favorite')}
                >
                  <Star size={15} fill={device.favorite ? 'currentColor' : 'none'} />
                  {device.favorite ? 'Favourited' : 'Favourite'}
                </button>
                <button
                  type="button"
                  className="btn btn-sm btn-secondary"
                  disabled={waking || !features.tool_wol || !device.mac}
                  title={
                    !features.tool_wol
                      ? 'Wake-on-LAN is disabled in feature flags'
                      : !device.mac
                        ? 'No MAC address known for this device'
                        : 'Send a Wake-on-LAN magic packet'
                  }
                  onClick={() => void wake()}
                >
                  {waking ? <Spinner size={14} /> : <Power size={15} />} Wake
                </button>
                <button
                  type="button"
                  className={cx('btn btn-sm btn-secondary', device.ignored && 'btn-active-soft')}
                  disabled={busy === 'ignore'}
                  title={device.ignored ? 'Stop ignoring alerts for this device' : 'Silence alerts for this device'}
                  onClick={() => void patch({ ignored: !device.ignored }, 'ignore', device.ignored ? 'Alerts resumed' : 'Device ignored')}
                >
                  <EyeOff size={15} /> {device.ignored ? 'Ignored' : 'Ignore'}
                </button>
              </div>

              <div className="drawer-body">
                <section className="drawer-section">
                  <h3>Name</h3>
                  <div className="inline-save">
                    <input
                      className="input"
                      value={nameDraft}
                      maxLength={64}
                      placeholder={device.hostname || device.ip || 'Device name'}
                      onChange={(e) => setNameDraft(e.target.value)}
                      onBlur={() => void saveName()}
                      onKeyDown={(e) => {
                        if (e.key === 'Enter') (e.target as HTMLInputElement).blur();
                        if (e.key === 'Escape') {
                          setNameDraft(device.name || '');
                          (e.target as HTMLInputElement).blur();
                        }
                      }}
                      aria-label="Custom device name"
                    />
                    {busy === 'name' && <Spinner size={16} />}
                  </div>
                  <p className="section-hint">Leave empty to use the discovered hostname or IP address.</p>
                </section>

                <section className="drawer-section">
                  <h3>Identity</h3>
                  <dl className="info-grid">
                    <div>
                      <dt>IP address</dt>
                      <dd className="mono">{device.ip || '—'}</dd>
                    </div>
                    <div>
                      <dt>MAC address</dt>
                      <dd className="mono">
                        {device.mac || '—'}
                        {device.is_randomized_mac && (
                          <span className="random-mac-note" title="Locally administered (randomized) MAC address">
                            <Lock size={11} /> randomized
                          </span>
                        )}
                      </dd>
                    </div>
                    <div>
                      <dt>Hostname</dt>
                      <dd>{device.hostname || '—'}</dd>
                    </div>
                    <div>
                      <dt>Vendor</dt>
                      <dd>{device.vendor || 'Unknown'}</dd>
                    </div>
                    <div>
                      <dt>Model</dt>
                      <dd>{device.model || '—'}</dd>
                    </div>
                    <div>
                      <dt>Operating system</dt>
                      <dd>{device.os_guess || '—'}</dd>
                    </div>
                    {device.http_title && (
                      <div className="span-2">
                        <dt>Web page title</dt>
                        <dd>{device.http_title}</dd>
                      </div>
                    )}
                    {device.ipv6.length > 0 && (
                      <div className="span-2">
                        <dt>IPv6</dt>
                        <dd className="mono small-mono">{device.ipv6.join(', ')}</dd>
                      </div>
                    )}
                  </dl>
                </section>

                <section className="drawer-section">
                  <h3>Type</h3>
                  <select
                    className="select"
                    value={device.type_override || ''}
                    disabled={busy === 'type'}
                    onChange={(e) => {
                      const v = e.target.value;
                      void patch(v ? { type_override: v } : { clear_type_override: true }, 'type');
                    }}
                    aria-label="Device type"
                  >
                    <option value="">Auto-detect ({typeLabel(device.device_type)})</option>
                    {typeOptions
                      .filter((t) => t.key !== 'computer')
                      .map((t) => (
                        <option key={t.key} value={t.key}>
                          {t.label}
                        </option>
                      ))}
                  </select>
                  <p className="section-hint">Override how Lantern classifies this device. Auto-detect uses ports, services and vendor clues.</p>
                </section>

                <section className="drawer-section">
                  <h3><Palette size={15} /> Icon &amp; colour</h3>
                  <div className="icon-picker" role="group" aria-label="Device icon">
                    <button
                      type="button"
                      className={cx('icon-choice', !device.custom_icon && 'is-active')}
                      title="Automatic icon"
                      onClick={() => void patch({ custom_icon: null }, 'icon')}
                    >
                      <DeviceIcon type={device.type_override || device.device_type} size={17} />
                      <span>Auto</span>
                    </button>
                    {CUSTOM_ICONS.map((ci) => {
                      const Icon = ci.icon;
                      return (
                        <button
                          key={ci.key}
                          type="button"
                          className={cx('icon-choice', device.custom_icon === ci.key && 'is-active')}
                          title={ci.label}
                          aria-label={ci.label}
                          onClick={() => void patch({ custom_icon: ci.key }, 'icon')}
                        >
                          <Icon size={17} />
                        </button>
                      );
                    })}
                  </div>
                  <div className="color-picker" role="group" aria-label="Device colour">
                    <button
                      type="button"
                      className={cx('color-choice auto', !device.custom_color && 'is-active')}
                      title="Automatic colour"
                      onClick={() => void patch({ custom_color: null }, 'color')}
                    >
                      Auto
                    </button>
                    {DEVICE_COLORS.map((c) => (
                      <button
                        key={c}
                        type="button"
                        className={cx('color-choice', device.custom_color?.toLowerCase() === c.toLowerCase() && 'is-active')}
                        style={{ background: c }}
                        title={c}
                        aria-label={`Colour ${c}`}
                        onClick={() => void patch({ custom_color: c }, 'color')}
                      />
                    ))}
                    <label className="color-custom" title="Pick a custom colour">
                      <input
                        type="color"
                        value={device.custom_color || color}
                        onChange={(e) => void patch({ custom_color: e.target.value }, 'color')}
                        aria-label="Custom colour"
                      />
                    </label>
                  </div>
                </section>

                <section className="drawer-section">
                  <h3><Tag size={15} /> Tags &amp; notes</h3>
                  <div className="tag-editor">
                    {device.tags.map((t) => (
                      <span key={t} className="tag-chip">
                        {t}
                        <button type="button" onClick={() => void removeTag(t)} aria-label={`Remove tag ${t}`} disabled={busy === 'tags'}>
                          <X size={12} />
                        </button>
                      </span>
                    ))}
                    <input
                      className="tag-input"
                      value={tagInput}
                      maxLength={24}
                      placeholder={device.tags.length ? 'Add another tag…' : 'Add a tag, press Enter'}
                      onChange={(e) => {
                        const v = e.target.value;
                        if (v.endsWith(',')) void addTag(v.slice(0, -1));
                        else setTagInput(v);
                      }}
                      onKeyDown={(e) => {
                        if (e.key === 'Enter') {
                          e.preventDefault();
                          void addTag(tagInput);
                        } else if (e.key === 'Backspace' && !tagInput && device.tags.length) {
                          void removeTag(device.tags[device.tags.length - 1]);
                        }
                      }}
                      onBlur={() => {
                        if (tagInput.trim()) void addTag(tagInput);
                      }}
                      aria-label="Add tag"
                    />
                  </div>
                  <textarea
                    className="textarea"
                    rows={3}
                    maxLength={2000}
                    placeholder="Notes about this device — where it lives, what it is for, login hints…"
                    value={notesDraft}
                    onChange={(e) => setNotesDraft(e.target.value)}
                    aria-label="Device notes"
                  />
                  <div className="notes-foot">
                    <span className="section-hint">{notesDraft.length}/2000</span>
                    {dirtyNotes && (
                      <span className="notes-actions">
                        <button type="button" className="btn btn-ghost btn-xs" onClick={() => setNotesDraft(device.notes)} disabled={busy === 'notes'}>
                          Reset
                        </button>
                        <button type="button" className="btn btn-primary btn-xs" onClick={() => void saveNotes()} disabled={busy === 'notes'}>
                          {busy === 'notes' ? <Spinner size={12} /> : <Check size={13} />} Save notes
                        </button>
                      </span>
                    )}
                  </div>
                </section>

                {(device.services.length > 0 || device.discovery_sources.length > 0) && (
                  <section className="drawer-section">
                    <h3><Globe size={15} /> Discovered services</h3>
                    {device.services.length > 0 && (
                      <div className="service-list">
                        {device.services.map((s, i) => (
                          <div key={i} className="service-chip" title={Object.entries(s.txt || {}).map(([k, v]) => `${k}=${v}`).join('\n') || s.kind}>
                            <strong>{s.name || s.kind}</strong>
                            <small>
                              {[s.kind, s.hostname, s.model, s.port ? `port ${s.port}` : null].filter(Boolean).join(' · ')}
                            </small>
                          </div>
                        ))}
                      </div>
                    )}
                    {device.discovery_sources.length > 0 && (
                      <div className="source-row">
                        <span className="muted">Found via</span>
                        {device.discovery_sources.map((s) => (
                          <Badge key={s} tone="neutral">{s}</Badge>
                        ))}
                      </div>
                    )}
                  </section>
                )}

                <section className="drawer-section">
                  <h3><Zap size={15} /> Open ports</h3>
                  {device.open_ports.length === 0 ? (
                    <p className="section-hint">No open TCP ports were detected on this device. Try a deeper scan profile to look at more ports.</p>
                  ) : (
                    <div className="table-wrap">
                      <table className="data-table compact">
                        <thead>
                          <tr>
                            <th>Port</th>
                            <th>Service</th>
                            <th>Banner</th>
                          </tr>
                        </thead>
                        <tbody>
                          {device.open_ports.map((p) => (
                            <tr key={`${p.port}-${p.protocol}`}>
                              <td className="mono">{p.port}/{p.protocol}</td>
                              <td>{p.service || 'unknown'}</td>
                              <td className="mono banner-cell" title={p.banner || ''}>{p.banner || '—'}</td>
                            </tr>
                          ))}
                        </tbody>
                      </table>
                    </div>
                  )}
                </section>

                <section className="drawer-section">
                  <h3><History size={15} /> Device history</h3>
                  {events.length === 0 ? (
                    <p className="section-hint">No events recorded for this device yet.</p>
                  ) : (
                    <ul className="drawer-events">
                      {events.slice(0, 12).map((ev) => {
                        const meta = eventMeta(ev.kind, ev.severity);
                        const Icon = meta.icon;
                        return (
                          <li key={ev.id}>
                            <span className={`event-icon tone-${meta.tone}`}><Icon size={14} /></span>
                            <div>
                              <strong>{ev.title}</strong>
                              <small>{ev.message}</small>
                            </div>
                            <time title={formatDateTime(ev.created_at)}>{formatRelative(ev.created_at)}</time>
                          </li>
                        );
                      })}
                    </ul>
                  )}
                </section>

                <section className="drawer-section">
                  <h3><Activity size={15} /> Uptime (last 7 days)</h3>
                  {uptime && uptime.uptime_percent !== null ? (
                    <>
                      <div className="uptime-head">
                        <strong>{uptime.uptime_percent.toFixed(1)}%</strong>
                        <span className="muted">online</span>
                      </div>
                      {uptime.samples.length > 0 && (
                        <div className="uptime-strip" aria-label="Recent online state changes">
                          {uptime.samples.slice(-40).map((s, i) => (
                            <span
                              key={`${s.ts}-${i}`}
                              className={cx('uptime-dot', s.online ? 'is-online' : 'is-offline')}
                              title={`${formatDateTime(s.ts)} — ${s.online ? 'online' : 'offline'}`}
                            />
                          ))}
                        </div>
                      )}
                      <p className="section-hint">Based on online/offline changes recorded by scans and automatic monitoring.</p>
                    </>
                  ) : (
                    <p className="section-hint">No uptime history yet. Lantern records online and offline changes after the next scans.</p>
                  )}
                </section>

                <section className="drawer-section">
                  <h3><Info size={15} /> First &amp; last seen</h3>
                  <dl className="info-grid">
                    <div>
                      <dt><Clock size={12} /> First seen</dt>
                      <dd title={formatDateTime(device.first_seen)}>{formatDateTime(device.first_seen)}</dd>
                    </div>
                    <div>
                      <dt><Wifi size={12} /> Last seen</dt>
                      <dd title={formatDateTime(device.last_seen)}>{formatRelative(device.last_seen)} · {formatDateTime(device.last_seen)}</dd>
                    </div>
                  </dl>
                </section>

                <section className="drawer-section danger-zone">
                  <div>
                    <h3><Trash2 size={15} /> Forget device</h3>
                    <p className="section-hint">Removes the device and its custom details. It will be discovered again on the next scan.</p>
                  </div>
                  <button type="button" className="btn btn-danger-soft btn-sm" onClick={() => setConfirmForget(true)}>
                    <Trash2 size={14} /> Forget
                  </button>
                </section>

                <div className="drawer-foot-links">
                  <button type="button" className="link-btn" onClick={() => navigate('activity')}>
                    <Bell size={14} /> All activity
                  </button>
                  <button type="button" className="link-btn" onClick={() => navigate('scans')}>
                    <RefreshCw size={14} /> Run another scan
                  </button>
                </div>
              </div>
            </>
          )}
        </aside>
      </div>

      <ConfirmDialog
        open={confirmForget}
        title={`Forget ${device ? displayName(device) : 'this device'}?`}
        message="It will disappear from your device list and alerts. A future scan will add it back as a new device. This cannot be undone."
        confirmLabel="Forget device"
        danger
        busy={forgetting}
        onConfirm={() => void forget()}
        onClose={() => setConfirmForget(false)}
      />
    </>
  );
}
