import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  Bell,
  BellOff,
  CheckCheck,
  ChevronRight,
  ExternalLink,
  History,
  Pencil,
  Plus,
  RefreshCw,
  Search,
  Send,
  Trash2,
  Webhook as WebhookIcon,
  X,
} from 'lucide-react';
import { useApp, useLiveRefresh } from '../context';
import type { EventRecord, Webhook, WebhookDelivery, WebhookFormat, WebhookInput } from '../types';
import { errorMessage } from '../api';
import { EVENT_KIND_FILTERS, eventMeta, matchesKindFilter } from '../eventMeta';
import { cx, dateGroupLabel, formatDateTime, formatRelative } from '../utils';
import {
  Badge,
  ConfirmDialog,
  EmptyState,
  ErrorBox,
  FeatureOff,
  Field,
  LoadingBlock,
  Modal,
  PageHeader,
  Spinner,
  Toggle,
} from '../components/Common';

type SubTab = 'events' | 'webhooks';

const WEBHOOK_EVENT_OPTIONS: { value: string; label: string; hint: string }[] = [
  { value: 'device.new', label: 'New device', hint: 'A device appeared for the first time.' },
  { value: 'device.offline', label: 'Device offline', hint: 'A previously online device stopped answering.' },
  { value: 'device.back_online', label: 'Device back online', hint: 'A known device came back.' },
  { value: 'device.ports', label: 'New open ports', hint: 'A known device started answering on a new port.' },
  { value: 'scan.completed', label: 'Scan completed', hint: 'A scan finished successfully.' },
  { value: 'scan.failed', label: 'Scan failed', hint: 'A scan could not finish.' },
  { value: 'speedtest.completed', label: 'Speed test completed', hint: 'A manual or scheduled speed test finished.' },
  { value: 'system', label: 'System', hint: 'Agent start-up and system notices.' },
];

const WEBHOOK_FORMATS: { value: WebhookFormat; label: string; hint: string }[] = [
  { value: 'json', label: 'Lantern JSON', hint: 'Full event envelope with X-Lantern-* headers and optional HMAC signature.' },
  { value: 'slack', label: 'Slack', hint: 'Slack incoming webhook JSON ({"text": "..."}).' },
  { value: 'discord', label: 'Discord', hint: 'Discord webhook JSON ({"content": "..."}).' },
  { value: 'ntfy', label: 'ntfy', hint: 'Plain text body for an ntfy topic URL, with a Title header.' },
];

function WebhookModal({
  initial,
  onClose,
  onSaved,
}: {
  initial: Webhook | null;
  onClose: () => void;
  onSaved: () => Promise<void> | void;
}) {
  const { api, toast } = useApp();
  const [name, setName] = useState(initial?.name || '');
  const [url, setUrl] = useState(initial?.url || '');
  const [secret, setSecret] = useState('');
  const [removeSecret, setRemoveSecret] = useState(false);
  const [format, setFormat] = useState<WebhookFormat>((initial?.format as WebhookFormat) || 'json');
  const [events, setEvents] = useState<string[]>(initial?.events || []);
  const [enabled, setEnabled] = useState(initial?.enabled ?? true);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const toggleEvent = (value: string) => {
    setEvents((list) => (list.includes(value) ? list.filter((x) => x !== value) : [...list, value]));
  };

  const save = async () => {
    setError(null);
    if (!/^https?:\/\//i.test(url.trim())) {
      setError('The URL must start with http:// or https://.');
      return;
    }
    setBusy(true);
    try {
      const body: WebhookInput = {
        name: name.trim(),
        url: url.trim(),
        format,
        events,
        enabled,
      };
      if (removeSecret) body.secret = ' ';
      else if (secret.trim()) body.secret = secret.trim();
      if (initial) {
        await api(`/webhooks/${encodeURIComponent(initial.id)}`, { method: 'PUT', json: body });
      } else {
        await api('/webhooks', { method: 'POST', json: body });
      }
      await onSaved();
      toast(initial ? 'Webhook updated' : 'Webhook created', 'success');
      onClose();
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
      size="md"
      title={initial ? 'Edit webhook' : 'New webhook'}
      subtitle="Lantern sends a POST request to this URL when selected events happen. Failed deliveries are retried twice (after 2 s and 8 s)."
      footer={
        <>
          <button type="button" className="btn btn-ghost" onClick={onClose} disabled={busy}>Cancel</button>
          <button type="button" className="btn btn-primary" onClick={() => void save()} disabled={busy}>
            {busy && <Spinner size={14} />} {initial ? 'Save webhook' : 'Create webhook'}
          </button>
        </>
      }
    >
      <div className="form-grid">
        {error && <div className="form-error span-2">{error}</div>}
        <Field label="Name" className="span-2" htmlFor="wh-name" hint="Optional — defaults to the URL host.">
          <input id="wh-name" className="input" value={name} maxLength={64} placeholder="e.g. Home Assistant alert" onChange={(e) => setName(e.target.value)} autoFocus />
        </Field>
        <Field label="Endpoint URL" className="span-2" htmlFor="wh-url" hint="Must be reachable from the agent. HTTPS is strongly recommended.">
          <input id="wh-url" className="input mono" value={url} placeholder="https://example.com/hooks/lantern" onChange={(e) => setUrl(e.target.value)} spellCheck={false} />
        </Field>
        <Field label="Payload format" className="span-2" htmlFor="wh-format" hint={WEBHOOK_FORMATS.find((f) => f.value === format)?.hint || ''}>
          <select id="wh-format" className="select" value={format} onChange={(e) => setFormat(e.target.value as WebhookFormat)}>
            {WEBHOOK_FORMATS.map((f) => (
              <option key={f.value} value={f.value}>{f.label}</option>
            ))}
          </select>
        </Field>
        <Field
          label="Signing secret (optional)"
          className="span-2"
          htmlFor="wh-secret"
          hint={
            initial?.secret
              ? 'A secret is saved. Leave this blank to keep it. When set, each request includes X-Lantern-Signature: sha256=HMAC_SHA256(secret, body).'
              : 'When set, each request includes X-Lantern-Signature: sha256=HMAC_SHA256(secret, body).'
          }
        >
          <input
            id="wh-secret"
            className="input mono"
            type="password"
            autoComplete="new-password"
            value={secret}
            placeholder={initial?.secret ? '•••••••• (saved — leave blank to keep)' : 'Optional shared secret'}
            onChange={(e) => {
              setSecret(e.target.value);
              if (e.target.value) setRemoveSecret(false);
            }}
            disabled={removeSecret}
          />
          {initial?.secret && (
            <label className="check-line">
              <input type="checkbox" checked={removeSecret} onChange={(e) => setRemoveSecret(e.target.checked)} />
              <span>Remove the saved signing secret</span>
            </label>
          )}
        </Field>
        <div className="span-2">
          <div className="field-label">Send me these events</div>
          <div className="check-grid">
            {WEBHOOK_EVENT_OPTIONS.map((o) => (
              <label key={o.value} className={cx('check-card', events.includes(o.value) && 'is-checked')}>
                <input type="checkbox" checked={events.includes(o.value)} onChange={() => toggleEvent(o.value)} />
                <span>
                  <strong>{o.label}</strong>
                  <small>{o.hint}</small>
                </span>
              </label>
            ))}
          </div>
          <div className="field-hint">Select none to deliver every event.</div>
        </div>
        <Field label="Delivery" className="span-2">
          <div className="toggle-inline">
            <Toggle checked={enabled} onChange={setEnabled} label="Webhook enabled" />
            <span>{enabled ? 'Enabled' : 'Paused — no deliveries'}</span>
          </div>
        </Field>
      </div>
    </Modal>
  );
}

export function ActivityPage() {
  const { api, route, navigate, features, toast } = useApp();
  const tab: SubTab = route.sub === 'webhooks' ? 'webhooks' : 'events';

  // Events state
  const [events, setEvents] = useState<EventRecord[]>([]);
  const [evLoading, setEvLoading] = useState(true);
  const [evError, setEvError] = useState<string | null>(null);
  const [kindFilter, setKindFilter] = useState('all');
  const [unreadOnly, setUnreadOnly] = useState(false);
  const [search, setSearch] = useState('');
  const [marking, setMarking] = useState(false);
  const [clearing, setClearing] = useState(false);
  const [confirmClear, setConfirmClear] = useState(false);
  const evLoaded = useRef(false);

  // Webhook state
  const [hooks, setHooks] = useState<Webhook[]>([]);
  const [hooksLoading, setHooksLoading] = useState(true);
  const [hooksError, setHooksError] = useState<string | null>(null);
  const [hookModal, setHookModal] = useState<{ initial: Webhook | null } | null>(null);
  const [deleteHook, setDeleteHook] = useState<Webhook | null>(null);
  const [deleteBusy, setDeleteBusy] = useState(false);
  const [testingId, setTestingId] = useState<string | null>(null);
  const [togglingId, setTogglingId] = useState<string | null>(null);
  const [historyFor, setHistoryFor] = useState<string | null>(null);
  const [deliveries, setDeliveries] = useState<WebhookDelivery[]>([]);
  const [historyLoading, setHistoryLoading] = useState(false);
  const hooksLoaded = useRef(false);

  const loadDeliveries = useCallback(
    async (hookId: string) => {
      setHistoryLoading(true);
      try {
        const list = await api<WebhookDelivery[]>(`/webhooks/${encodeURIComponent(hookId)}/deliveries`);
        setDeliveries(list);
      } catch (err) {
        toast(errorMessage(err), 'error');
      } finally {
        setHistoryLoading(false);
      }
    },
    [api, toast],
  );

  const toggleHistory = (hookId: string) => {
    if (historyFor === hookId) {
      setHistoryFor(null);
      return;
    }
    setHistoryFor(hookId);
    setDeliveries([]);
    void loadDeliveries(hookId);
  };

  const loadEvents = useCallback(
    async (initial = false) => {
      if (initial) setEvLoading(true);
      try {
        const list = await api<EventRecord[]>('/events?limit=200');
        setEvents(list);
        setEvError(null);
        evLoaded.current = true;
      } catch (err) {
        if (!evLoaded.current) setEvError(errorMessage(err));
      } finally {
        if (initial) setEvLoading(false);
      }
    },
    [api],
  );

  const loadHooks = useCallback(
    async (initial = false) => {
      if (!features.webhooks) {
        setHooksLoading(false);
        return;
      }
      if (initial) setHooksLoading(true);
      try {
        const list = await api<Webhook[]>('/webhooks');
        setHooks(list);
        setHooksError(null);
        hooksLoaded.current = true;
      } catch (err) {
        if (!hooksLoaded.current) setHooksError(errorMessage(err));
      } finally {
        if (initial) setHooksLoading(false);
      }
    },
    [api, features.webhooks],
  );

  useEffect(() => {
    void loadEvents(true);
  }, [loadEvents]);

  useEffect(() => {
    void loadHooks(true);
  }, [loadHooks]);

  useLiveRefresh(() => {
    void loadEvents(false);
    void loadHooks(false);
  });

  const markRead = async (ev: EventRecord) => {
    if (ev.read) return;
    setEvents((list) => list.map((e) => (e.id === ev.id ? { ...e, read: true } : e)));
    try {
      await api(`/events/${encodeURIComponent(ev.id)}/read`, { method: 'POST' });
    } catch (err) {
      toast(errorMessage(err), 'error');
      await loadEvents(false);
    }
  };

  const markAllRead = async () => {
    setMarking(true);
    try {
      const res = await api<{ ok: boolean; marked: number }>('/events/read-all', { method: 'POST' });
      setEvents((list) => list.map((e) => ({ ...e, read: true })));
      toast(res.marked ? `${res.marked} alert${res.marked === 1 ? '' : 's'} marked as read` : 'Nothing to mark', 'success');
    } catch (err) {
      toast(errorMessage(err), 'error');
    } finally {
      setMarking(false);
    }
  };

  const clearEvents = async () => {
    setClearing(true);
    try {
      await api('/events', { method: 'DELETE' });
      setEvents([]);
      setConfirmClear(false);
      toast('Activity cleared', 'success');
    } catch (err) {
      toast(errorMessage(err), 'error');
    } finally {
      setClearing(false);
    }
  };

  const toggleHook = async (hook: Webhook, enabled: boolean) => {
    setTogglingId(hook.id);
    try {
      const updated = await api<Webhook>(`/webhooks/${encodeURIComponent(hook.id)}`, {
        method: 'PUT',
        json: { name: hook.name, url: hook.url, format: hook.format || 'json', events: hook.events, enabled } satisfies WebhookInput,
      });
      setHooks((list) => list.map((h) => (h.id === hook.id ? updated : h)));
    } catch (err) {
      toast(errorMessage(err), 'error');
    } finally {
      setTogglingId(null);
    }
  };

  const testHook = async (hook: Webhook) => {
    setTestingId(hook.id);
    try {
      const res = await api<{ ok: boolean; message: string; status: string }>(`/webhooks/${encodeURIComponent(hook.id)}/test`, {
        method: 'POST',
      });
      toast(res.message, res.ok ? 'success' : 'error');
      await loadHooks(false);
    } catch (err) {
      toast(errorMessage(err), 'error');
    } finally {
      setTestingId(null);
    }
  };

  const confirmDeleteHook = async () => {
    if (!deleteHook) return;
    setDeleteBusy(true);
    try {
      await api(`/webhooks/${encodeURIComponent(deleteHook.id)}`, { method: 'DELETE' });
      toast('Webhook deleted', 'success');
      setDeleteHook(null);
      await loadHooks(false);
    } catch (err) {
      toast(errorMessage(err), 'error');
    } finally {
      setDeleteBusy(false);
    }
  };

  const unreadCount = useMemo(() => events.filter((e) => !e.read).length, [events]);

  const filtered = useMemo(() => {
    const q = search.trim().toLowerCase();
    return events.filter((ev) => {
      if (unreadOnly && ev.read) return false;
      if (!matchesKindFilter(ev.kind, kindFilter)) return false;
      if (q && !`${ev.title} ${ev.message} ${ev.kind}`.toLowerCase().includes(q)) return false;
      return true;
    });
  }, [events, kindFilter, unreadOnly, search]);

  const groups = useMemo(() => {
    const map = new Map<string, EventRecord[]>();
    for (const ev of filtered) {
      const label = dateGroupLabel(ev.created_at);
      const arr = map.get(label);
      if (arr) arr.push(ev);
      else map.set(label, [ev]);
    }
    return [...map.entries()];
  }, [filtered]);

  const filtersDirty = kindFilter !== 'all' || unreadOnly || search.trim() !== '';

  return (
    <div className="page activity-page">
      <PageHeader
        title="Activity"
        subtitle="Everything Lantern noticed, in one timeline — and the webhooks that send it elsewhere."
        actions={
          tab === 'events' ? (
            <>
              <button type="button" className="btn btn-secondary" onClick={() => void markAllRead()} disabled={marking || unreadCount === 0}>
                {marking ? <Spinner size={15} /> : <CheckCheck size={15} />} Mark all read
              </button>
              <button type="button" className="btn btn-danger-soft" onClick={() => setConfirmClear(true)} disabled={events.length === 0}>
                <Trash2 size={15} /> Clear
              </button>
            </>
          ) : tab === 'webhooks' && features.webhooks ? (
            <button type="button" className="btn btn-primary" onClick={() => setHookModal({ initial: null })}>
              <Plus size={16} /> New webhook
            </button>
          ) : undefined
        }
      />

      <div className="tabs">
        <button type="button" className={cx('tab', tab === 'events' && 'is-active')} onClick={() => navigate('activity')}>
          <Bell size={16} /> Timeline {unreadCount > 0 && <span className="tab-count">{unreadCount}</span>}
        </button>
        <button type="button" className={cx('tab', tab === 'webhooks' && 'is-active')} onClick={() => navigate('activity', 'webhooks')}>
          <WebhookIcon size={16} /> Webhooks {!features.webhooks && <span className="tab-lock">off</span>}
        </button>
      </div>

      {tab === 'events' && (
        <>
          <div className="card filter-bar">
            <div className="filter-row">
              <div className="input-wrap filter-search">
                <Search size={16} className="input-leading" />
                <input
                  className="input has-leading has-trailing"
                  placeholder="Search activity…"
                  value={search}
                  onChange={(e) => setSearch(e.target.value)}
                  aria-label="Search activity"
                />
                {search && (
                  <button type="button" className="input-icon-btn" onClick={() => setSearch('')} aria-label="Clear search">
                    <X size={15} />
                  </button>
                )}
              </div>
              <div className="filter-controls">
                <button type="button" className={cx('filter-chip', unreadOnly && 'is-active')} onClick={() => setUnreadOnly((v) => !v)}>
                  <Bell size={13} /> Unread only
                </button>
                <select className="select" value={kindFilter} onChange={(e) => setKindFilter(e.target.value)} aria-label="Filter by event type">
                  {EVENT_KIND_FILTERS.map((f) => (
                    <option key={f.value} value={f.value}>{f.label}</option>
                  ))}
                </select>
              </div>
            </div>
          </div>

          {evLoading && events.length === 0 ? (
            <LoadingBlock label="Loading activity…" />
          ) : evError && events.length === 0 ? (
            <ErrorBox message={evError} onRetry={() => void loadEvents(true)} />
          ) : events.length === 0 ? (
            <div className="card">
              <EmptyState
                icon={<BellOff size={26} />}
                title="No activity yet"
                text="When a scan finds a new device, a device goes offline or a speed test finishes, it shows up here."
                action={
                  <button type="button" className="btn btn-secondary" onClick={() => navigate('scans')}>
                    Go to Scan center <ChevronRight size={15} />
                  </button>
                }
              />
            </div>
          ) : filtered.length === 0 ? (
            <div className="card">
              <EmptyState
                icon={<Search size={24} />}
                title="No events match"
                text="Try a different search or filter."
                action={
                  <button
                    type="button"
                    className="btn btn-secondary"
                    onClick={() => {
                      setKindFilter('all');
                      setUnreadOnly(false);
                      setSearch('');
                    }}
                  >
                    Clear filters
                  </button>
                }
              />
            </div>
          ) : (
            <div className="event-groups">
              {groups.map(([label, list]) => (
                <section key={label} className="event-group">
                  <h3 className="event-group-title">{label}</h3>
                  <div className="card event-list">
                    {list.map((ev) => {
                      const meta = eventMeta(ev.kind, ev.severity);
                      const Icon = meta.icon;
                      return (
                        <div key={ev.id} className={cx('event-row', !ev.read && 'is-unread')} role="listitem">
                          <button
                            type="button"
                            className="event-row-main"
                            onClick={() => void markRead(ev)}
                            title={ev.read ? 'Already read' : 'Mark as read'}
                          >
                            <span className={`event-icon tone-${meta.tone}`}><Icon size={16} /></span>
                            <span className="event-row-text">
                              <strong>{ev.title}</strong>
                              <small>{ev.message}</small>
                              <span className="event-kind mono">{ev.kind}</span>
                            </span>
                          </button>
                          <div className="event-row-side">
                            <time title={formatDateTime(ev.created_at)}>{formatDateTime(ev.created_at)}</time>
                            {ev.device_id && (
                              <button
                                type="button"
                                className="btn btn-ghost btn-xs"
                                onClick={() => navigate('devices', ev.device_id as string)}
                                title="Open this device"
                              >
                                Device <ExternalLink size={12} />
                              </button>
                            )}
                            {!ev.read ? <span className="unread-dot" title="Unread" /> : <span className="read-dot" title="Read" />}
                          </div>
                        </div>
                      );
                    })}
                  </div>
                </section>
              ))}
              {filtersDirty && (
                <div className="filter-foot">
                  Showing {filtered.length} of {events.length} events
                </div>
              )}
            </div>
          )}
        </>
      )}

      {tab === 'webhooks' && (
        <>
          {!features.webhooks ? (
            <FeatureOff
              title="Webhooks are turned off"
              message="Enable the “Webhooks” feature flag to push new-device and status events to other tools like Home Assistant, Slack bridges or your own scripts."
            />
          ) : hooksLoading && hooks.length === 0 ? (
            <LoadingBlock label="Loading webhooks…" />
          ) : hooksError && hooks.length === 0 ? (
            <ErrorBox message={hooksError} onRetry={() => void loadHooks(true)} />
          ) : hooks.length === 0 ? (
            <div className="card">
              <EmptyState
                icon={<WebhookIcon size={26} />}
                title="No webhooks yet"
                text="Send events to any HTTP endpoint. Each delivery is a JSON POST with the event, agent info and an optional HMAC signature."
                action={
                  <button type="button" className="btn btn-primary" onClick={() => setHookModal({ initial: null })}>
                    <Plus size={16} /> Create your first webhook
                  </button>
                }
              />
            </div>
          ) : (
            <>
              <div className="info-strip">
                <Send size={16} />
                <span>
                  Deliveries are <span className="mono">POST</span> requests with headers <span className="mono">X-Lantern-Event</span>, <span className="mono">X-Lantern-Delivery</span> and, when a secret is set, <span className="mono">X-Lantern-Signature: sha256=…</span> (HMAC-SHA256 of the raw body). Each delivery is tried up to 3 times (after 2 s and 8 s); the request timeout is 6 seconds. Formats: Lantern JSON, Slack, Discord or ntfy.
                </span>
              </div>
              <div className="webhook-grid">
                {hooks.map((h) => {
                  const statusOk = h.last_status?.startsWith('ok');
                  const statusFail = h.last_status?.startsWith('failed');
                  return (
                    <article key={h.id} className={cx('card webhook-card', !h.enabled && 'is-paused')}>
                      <div className="webhook-head">
                        <span className="webhook-icon"><WebhookIcon size={19} /></span>
                        <div className="webhook-title">
                          <h3>{h.name}</h3>
                          <span className="mono webhook-url" title={h.url}>{h.url}</span>
                        </div>
                        <Toggle
                          checked={h.enabled}
                          onChange={(v) => void toggleHook(h, v)}
                          disabled={togglingId === h.id}
                          label={`Enable webhook ${h.name}`}
                        />
                      </div>
                      <div className="webhook-events">
                        {h.events.length === 0 ? (
                          <Badge tone="info">All events</Badge>
                        ) : (
                          h.events.map((ev) => <Badge key={ev} tone="neutral">{ev}</Badge>)
                        )}
                        {h.secret && <Badge tone="violet">Signed</Badge>}
                        {h.format && h.format !== 'json' && <Badge tone="info">{h.format}</Badge>}
                      </div>
                      <div className="webhook-status">
                        <span className="muted">Last delivery</span>
                        {h.last_status ? (
                          <>
                            <Badge tone={statusOk ? 'success' : statusFail ? 'danger' : 'neutral'}>
                              {statusOk ? 'Delivered' : statusFail ? 'Failed' : 'Unknown'}
                            </Badge>
                            <small title={h.last_status}>{formatRelative(h.last_triggered_at)}</small>
                          </>
                        ) : (
                          <small>Never triggered</small>
                        )}
                        {h.last_status && <span className="webhook-last-msg" title={h.last_status}>{h.last_status}</span>}
                      </div>
                      <div className="webhook-actions">
                        <button type="button" className="btn btn-secondary btn-sm" onClick={() => void testHook(h)} disabled={testingId === h.id}>
                          {testingId === h.id ? <Spinner size={13} /> : <Send size={14} />} Test
                        </button>
                        <button type="button" className="btn btn-secondary btn-sm" onClick={() => setHookModal({ initial: h })}>
                          <Pencil size={14} /> Edit
                        </button>
                        <button type="button" className="btn btn-secondary btn-sm" onClick={() => toggleHistory(h.id)}>
                          <History size={14} /> History
                        </button>
                        <button type="button" className="icon-btn danger-hover push-right" title="Delete webhook" aria-label={`Delete webhook ${h.name}`} onClick={() => setDeleteHook(h)}>
                          <Trash2 size={15} />
                        </button>
                      </div>
                      {historyFor === h.id && (
                        <div className="webhook-history">
                          {historyLoading ? (
                            <small>Loading delivery history…</small>
                          ) : deliveries.length === 0 ? (
                            <small>No deliveries recorded yet.</small>
                          ) : (
                            <table className="data-table compact">
                              <thead>
                                <tr>
                                  <th>When</th>
                                  <th>Event</th>
                                  <th>Result</th>
                                  <th>Tries</th>
                                </tr>
                              </thead>
                              <tbody>
                                {deliveries.map((d) => (
                                  <tr key={d.id}>
                                    <td title={formatDateTime(d.created_at)}>{formatRelative(d.created_at)}</td>
                                    <td className="mono">{d.event_kind}</td>
                                    <td title={d.status}>
                                      <Badge tone={d.ok ? 'success' : 'danger'}>{d.ok ? 'Delivered' : 'Failed'}</Badge>{' '}
                                      <small className="mono">{d.status}</small>
                                    </td>
                                    <td>{d.attempts}</td>
                                  </tr>
                                ))}
                              </tbody>
                            </table>
                          )}
                        </div>
                      )}
                    </article>
                  );
                })}
              </div>
              <div className="filter-foot">
                <button type="button" className="link-btn" onClick={() => void loadHooks(false)}>
                  <RefreshCw size={13} /> Refresh delivery status
                </button>
              </div>
            </>
          )}
        </>
      )}

      {hookModal && (
        <WebhookModal
          initial={hookModal.initial}
          onClose={() => setHookModal(null)}
          onSaved={() => loadHooks(false)}
        />
      )}

      <ConfirmDialog
        open={confirmClear}
        title="Clear all activity?"
        message="Every event in the timeline will be removed, including unread alerts. Devices, scans and webhook history are not affected. This cannot be undone."
        confirmLabel="Clear activity"
        danger
        busy={clearing}
        onConfirm={() => void clearEvents()}
        onClose={() => setConfirmClear(false)}
      />
      <ConfirmDialog
        open={!!deleteHook}
        title={`Delete webhook “${deleteHook?.name || ''}”?`}
        message="No more events will be sent to this endpoint."
        confirmLabel="Delete webhook"
        danger
        busy={deleteBusy}
        onConfirm={() => void confirmDeleteHook()}
        onClose={() => setDeleteHook(null)}
      />
    </div>
  );
}
