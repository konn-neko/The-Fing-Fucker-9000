import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  Check,
  Clock,
  Copy,
  Eye,
  EyeOff,
  Gauge,
  Layers,
  Moon,
  Pencil,
  Play,
  Plus,
  Radar,
  RefreshCw,
  Repeat,
  SlidersHorizontal,
  Square,
  Trash2,
  X,
  Zap,
  type LucideIcon,
} from 'lucide-react';
import { useApp, useLiveRefresh } from '../context';
import type { GeneralSettings, ScanProfile, ScanRecord, Schedule } from '../types';
import { errorMessage } from '../api';
import {
  cx,
  formatDateTime,
  formatDuration,
  formatInterval,
  formatRelative,
  kindLabel,
  parseTargets,
  phaseLabel,
  statusLabel,
} from '../utils';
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
import { MiniRing } from '../components/Charts';

type SubTab = 'scans' | 'profiles' | 'schedules';

function kindIcon(kind: string): LucideIcon {
  switch (kind) {
    case 'quick':
      return Zap;
    case 'balanced':
      return Layers;
    case 'deep':
      return Radar;
    case 'passive':
      return Eye;
    case 'stealth':
      return Moon;
    default:
      return SlidersHorizontal;
  }
}

function StatusBadge({ status }: { status: string }) {
  const tone =
    status === 'done' ? 'success' : status === 'running' || status === 'queued' ? 'info' : status === 'failed' ? 'danger' : 'neutral';
  return (
    <Badge tone={tone} dot>
      {status === 'running' && <Spinner size={11} />}
      {statusLabel(status)}
    </Badge>
  );
}

function emptyProfile(): ScanProfile {
  return {
    id: '',
    name: '',
    description: '',
    builtin: false,
    kind: 'custom',
    ports: 'top:32',
    ping: true,
    passive_arp: true,
    mdns: true,
    ssdp: true,
    netbios: false,
    reverse_dns: true,
    banner_grab: true,
    http_fingerprint: false,
    timeout_ms: 500,
    concurrency: 192,
    target: null,
    max_hosts: 4096,
  };
}

const PORT_PRESETS: { value: string; label: string }[] = [
  { value: 'top:32', label: 'Top 32' },
  { value: 'top:100', label: 'Top 100' },
  { value: 'top:1000', label: 'Top 1000' },
  { value: '1-1024', label: '1–1024' },
  { value: 'none', label: 'No ports' },
];

const PROFILE_FLAG_FIELDS: { key: keyof ScanProfile; label: string; hint: string }[] = [
  { key: 'ping', label: 'Ping sweep', hint: 'Find live hosts with ICMP echo.' },
  { key: 'passive_arp', label: 'ARP / neighbour table', hint: 'Read local ARP and neighbour caches where the operating system allows it. Very quick and quiet.' },
  { key: 'mdns', label: 'mDNS / Bonjour', hint: 'Ask devices to announce services like printers, TVs and speakers.' },
  { key: 'ssdp', label: 'SSDP / UPnP', hint: 'Discover media servers, routers and smart devices.' },
  { key: 'netbios', label: 'NetBIOS', hint: 'Resolve Windows-style names and workgroups.' },
  { key: 'reverse_dns', label: 'Reverse DNS', hint: 'Turn IP addresses into hostnames using your DNS servers.' },
  { key: 'banner_grab', label: 'Service banners', hint: 'Read greetings from open ports to identify software.' },
  { key: 'http_fingerprint', label: 'Web fingerprinting', hint: 'Fetch page titles and headers from web interfaces.' },
];

function ProfileEditorModal({
  initial,
  isNew,
  onClose,
  onSaved,
}: {
  initial: ScanProfile;
  isNew: boolean;
  onClose: () => void;
  onSaved: () => Promise<void> | void;
}) {
  const { api, toast } = useApp();
  const [draft, setDraft] = useState<ScanProfile>({ ...initial });
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const set = <K extends keyof ScanProfile>(key: K, value: ScanProfile[K]) => setDraft((d) => ({ ...d, [key]: value }));

  const save = async () => {
    setError(null);
    if (!draft.name.trim()) {
      setError('Give the profile a name.');
      return;
    }
    setBusy(true);
    try {
      const payload: ScanProfile = {
        ...draft,
        name: draft.name.trim(),
        description: draft.description.trim(),
        ports: draft.ports.trim(),
        kind: draft.kind.trim() || 'custom',
        target: draft.target?.trim() ? draft.target.trim() : null,
        builtin: false,
        id: isNew ? '' : draft.id,
      };
      if (isNew) {
        await api<ScanProfile>('/profiles', { method: 'POST', json: payload });
      } else {
        await api<ScanProfile>(`/profiles/${encodeURIComponent(draft.id)}`, { method: 'PUT', json: payload });
      }
      await onSaved();
      toast(isNew ? 'Scan profile created' : 'Scan profile saved', 'success');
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
      size="lg"
      title={isNew ? 'New scan profile' : 'Edit scan profile'}
      subtitle="Profiles control how Lantern looks for devices, which ports it checks and how patient it is."
      footer={
        <>
          <button type="button" className="btn btn-ghost" onClick={onClose} disabled={busy}>
            Cancel
          </button>
          <button type="button" className="btn btn-primary" onClick={() => void save()} disabled={busy}>
            {busy && <Spinner size={14} />} {isNew ? 'Create profile' : 'Save changes'}
          </button>
        </>
      }
    >
      <div className="form-grid">
        {error && <div className="form-error span-2">{error}</div>}
        <Field label="Profile name" htmlFor="pf-name">
          <input
            id="pf-name"
            className="input"
            value={draft.name}
            maxLength={64}
            placeholder="e.g. Late-night quiet scan"
            onChange={(e) => set('name', e.target.value)}
            autoFocus
          />
        </Field>
        <Field label="Kind" hint="A label used for grouping and icons." htmlFor="pf-kind">
          <select id="pf-kind" className="select" value={draft.kind} onChange={(e) => set('kind', e.target.value)}>
            <option value="custom">Custom</option>
            <option value="quick">Quick</option>
            <option value="balanced">Balanced</option>
            <option value="deep">Deep</option>
            <option value="passive">Passive</option>
            <option value="stealth">Quiet (stealth)</option>
          </select>
        </Field>
        <Field label="Description" className="span-2" hint="Shown when picking a scan type." htmlFor="pf-desc">
          <input
            id="pf-desc"
            className="input"
            value={draft.description}
            maxLength={240}
            placeholder="What is this profile good for?"
            onChange={(e) => set('description', e.target.value)}
          />
        </Field>

        <Field
          label="Ports to scan"
          className="span-2"
          hint="Use top:N, none, single ports (22,80), ranges (1-1024) or a mix: 22,80,443,8000-8010. The feature flag for port scanning still applies."
          htmlFor="pf-ports"
        >
          <div className="input-wrap">
            <input
              id="pf-ports"
              className="input mono"
              value={draft.ports}
              placeholder="top:100"
              onChange={(e) => set('ports', e.target.value)}
              spellCheck={false}
            />
          </div>
          <div className="preset-row">
            {PORT_PRESETS.map((p) => (
              <button
                key={p.value}
                type="button"
                className={cx('filter-chip sm', draft.ports.trim() === p.value && 'is-active')}
                onClick={() => set('ports', p.value)}
              >
                {p.label}
              </button>
            ))}
          </div>
        </Field>

        <Field label="Only scan this target (optional)" className="span-2" hint="Leave empty to use the local network. Accepts a CIDR range, IP or hostname, e.g. 192.168.1.0/24." htmlFor="pf-target">
          <input
            id="pf-target"
            className="input mono"
            value={draft.target || ''}
            placeholder="Auto — local network"
            onChange={(e) => set('target', e.target.value || null)}
            spellCheck={false}
          />
        </Field>

        <Field label="Host timeout (ms)" hint="How long to wait for each host. 100–10000. Higher is slower but finds more." htmlFor="pf-timeout">
          <input
            id="pf-timeout"
            type="number"
            className="input"
            min={100}
            max={10000}
            step={50}
            value={draft.timeout_ms}
            onChange={(e) => set('timeout_ms', Number(e.target.value) || 500)}
          />
        </Field>
        <Field label="Parallel checks" hint="4–1024. How many hosts or ports to probe at once." htmlFor="pf-concurrency">
          <input
            id="pf-concurrency"
            type="number"
            className="input"
            min={4}
            max={1024}
            value={draft.concurrency}
            onChange={(e) => set('concurrency', Number(e.target.value) || 64)}
          />
        </Field>
        <Field label="Maximum hosts" hint="Safety cap for large ranges (1–65536)." htmlFor="pf-max-hosts">
          <input
            id="pf-max-hosts"
            type="number"
            className="input"
            min={1}
            max={65536}
            value={draft.max_hosts}
            onChange={(e) => set('max_hosts', Number(e.target.value) || 4096)}
          />
        </Field>
      </div>

      <div className="profile-flags">
        <h3>Discovery methods</h3>
        <div className="toggle-grid">
          {PROFILE_FLAG_FIELDS.map((f) => (
            <div key={String(f.key)} className="toggle-row">
              <div>
                <strong>{f.label}</strong>
                <small>{f.hint}</small>
              </div>
              <Toggle
                checked={Boolean(draft[f.key])}
                onChange={(v) => set(f.key, v as never)}
                label={f.label}
              />
            </div>
          ))}
        </div>
      </div>
    </Modal>
  );
}

const UTC_OFFSETS = [
  -720, -660, -600, -540, -480, -420, -360, -300, -240, -210, -180, -120, -60, 0, 60, 120, 180, 210, 240, 270,
  300, 330, 345, 360, 390, 420, 480, 525, 540, 570, 600, 630, 660, 720, 765, 780, 840,
];

function utcOffsetLabel(minutes: number): string {
  const sign = minutes < 0 ? '-' : '+';
  const abs = Math.abs(minutes);
  return `UTC${sign}${String(Math.floor(abs / 60)).padStart(2, '0')}:${String(abs % 60).padStart(2, '0')}`;
}

function scheduleSummary(s: Schedule, profiles: ScanProfile[]): string {
  const task = s.kind === 'speedtest' ? 'Speed test' : profiles.find((p) => p.id === s.profile_id)?.name || s.profile_id || 'Scan';
  const timing = s.daily_time
    ? `Daily at ${s.daily_time}${s.utc_offset_minutes != null ? ` (${utcOffsetLabel(s.utc_offset_minutes)})` : ' (agent local time)'}`
    : formatInterval(s.interval_minutes);
  return `${task} · ${timing}`;
}

function ScheduleModal({
  initial,
  profiles,
  onClose,
  onSaved,
}: {
  initial: Schedule | null;
  profiles: ScanProfile[];
  onClose: () => void;
  onSaved: () => Promise<void> | void;
}) {
  const { api, toast } = useApp();
  const initialUnit: 'minutes' | 'hours' | 'days' = !initial
    ? 'hours'
    : initial.interval_minutes % 1440 === 0
      ? 'days'
      : initial.interval_minutes % 60 === 0
        ? 'hours'
        : 'minutes';
  const initialValue = initial
    ? initialUnit === 'days'
      ? initial.interval_minutes / 1440
      : initialUnit === 'hours'
        ? initial.interval_minutes / 60
        : initial.interval_minutes
    : 6;
  const initialOffset = initial?.utc_offset_minutes;
  const [name, setName] = useState(initial?.name || '');
  const [kind, setKind] = useState<'scan' | 'speedtest'>(initial?.kind === 'speedtest' ? 'speedtest' : 'scan');
  const [profileId, setProfileId] = useState(initial?.profile_id || profiles.find((p) => p.id === 'balanced')?.id || profiles[0]?.id || '');
  const [target, setTarget] = useState(initial?.target || '');
  const [timing, setTiming] = useState<'interval' | 'daily'>(initial?.daily_time ? 'daily' : 'interval');
  const [amount, setAmount] = useState<string>(String(initialValue));
  const [unit, setUnit] = useState<'minutes' | 'hours' | 'days'>(initialUnit);
  const [dailyTime, setDailyTime] = useState(initial?.daily_time || '03:00');
  const [timezone, setTimezone] = useState(initialOffset != null ? String(initialOffset) : 'local');
  const [enabled, setEnabled] = useState(initial?.enabled ?? true);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const offsetOptions = useMemo(() => {
    const list = [...UTC_OFFSETS];
    if (initialOffset != null && !list.includes(initialOffset)) list.push(initialOffset);
    return list.sort((a, b) => a - b);
  }, [initialOffset]);

  const save = async () => {
    setError(null);
    let minutes: number | undefined;
    if (timing === 'interval') {
      const n = Number(amount);
      if (!isFinite(n) || n <= 0) {
        setError('Enter an interval larger than zero.');
        return;
      }
      minutes = Math.round(n * (unit === 'minutes' ? 1 : unit === 'hours' ? 60 : 1440));
      if (minutes < 1 || minutes > 43200) {
        setError('Interval must be between 1 minute and 30 days.');
        return;
      }
    } else if (!/^([01]\d|2[0-3]):[0-5]\d$/.test(dailyTime)) {
      setError('Choose a valid daily time (HH:MM).');
      return;
    }
    if (kind === 'scan' && !profileId) {
      setError('Choose a scan profile.');
      return;
    }
    setBusy(true);
    try {
      const body: Record<string, unknown> = {
        name: name.trim(),
        kind,
        profile_id: kind === 'scan' ? profileId : null,
        target: kind === 'scan' ? target.trim() : '',
        daily_time: timing === 'daily' ? dailyTime : '',
        enabled,
      };
      if (timing === 'interval' && minutes != null) body.interval_minutes = minutes;
      if (timing === 'daily' && timezone !== 'local') body.utc_offset_minutes = Number(timezone);
      else body.clear_utc_offset = true;
      if (initial) {
        await api(`/schedules/${encodeURIComponent(initial.id)}`, { method: 'PATCH', json: body });
      } else {
        await api('/schedules', { method: 'POST', json: body });
      }
      await onSaved();
      toast(initial ? 'Schedule updated' : 'Schedule created', 'success');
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
      title={initial ? 'Edit scheduled task' : 'New scheduled task'}
      subtitle="Run a scan or a speed test automatically, on an interval or at a set time each day."
      footer={
        <>
          <button type="button" className="btn btn-ghost" onClick={onClose} disabled={busy}>Cancel</button>
          <button type="button" className="btn btn-primary" onClick={() => void save()} disabled={busy}>
            {busy && <Spinner size={14} />} {initial ? 'Save schedule' : 'Create schedule'}
          </button>
        </>
      }
    >
      <div className="form-grid">
        {error && <div className="form-error span-2">{error}</div>}
        <Field label="Schedule name" className="span-2" htmlFor="sc-name" hint="Optional — a default name is used when empty.">
          <input id="sc-name" className="input" value={name} maxLength={64} placeholder="e.g. Morning check" onChange={(e) => setName(e.target.value)} autoFocus />
        </Field>
        <Field label="Task" className="span-2" htmlFor="sc-kind" hint="Speed test schedules run Lantern's built-in speed test at the scheduled time.">
          <select id="sc-kind" className="select" value={kind} onChange={(e) => setKind(e.target.value as 'scan' | 'speedtest')}>
            <option value="scan">Network scan</option>
            <option value="speedtest">Speed test</option>
          </select>
        </Field>
        {kind === 'scan' && (
          <>
            <Field label="Scan profile" className="span-2" htmlFor="sc-profile">
              <select id="sc-profile" className="select" value={profileId} onChange={(e) => setProfileId(e.target.value)}>
                {profiles.map((p) => (
                  <option key={p.id} value={p.id}>
                    {p.name} {p.builtin ? '' : '(custom)'}
                  </option>
                ))}
              </select>
            </Field>
            <Field label="Target (optional)" className="span-2" htmlFor="sc-target" hint="Leave empty for the local network, or enter a CIDR range like 192.168.1.0/24.">
              <input id="sc-target" className="input mono" value={target} placeholder="Auto — local network" onChange={(e) => setTarget(e.target.value)} spellCheck={false} />
            </Field>
          </>
        )}
        <Field label="Timing" htmlFor="sc-timing">
          <select id="sc-timing" className="select" value={timing} onChange={(e) => setTiming(e.target.value as 'interval' | 'daily')}>
            <option value="interval">Repeats every…</option>
            <option value="daily">At a set time each day</option>
          </select>
        </Field>
        {timing === 'interval' ? (
          <Field label="Repeat every" htmlFor="sc-amount">
            <div className="inline-pair">
              <input
                id="sc-amount"
                type="number"
                className="input"
                min={1}
                step={1}
                value={amount}
                onChange={(e) => setAmount(e.target.value)}
              />
              <select className="select" value={unit} onChange={(e) => setUnit(e.target.value as typeof unit)} aria-label="Interval unit">
                <option value="minutes">minutes</option>
                <option value="hours">hours</option>
                <option value="days">days</option>
              </select>
            </div>
          </Field>
        ) : (
          <Field label="Time of day" htmlFor="sc-daily-time">
            <input id="sc-daily-time" type="time" className="input" value={dailyTime} onChange={(e) => setDailyTime(e.target.value)} />
          </Field>
        )}
        {timing === 'daily' && (
          <Field label="Time zone" className="span-2" htmlFor="sc-tz" hint="Pick the agent's local time zone, or a fixed UTC offset for daylight-saving changes.">
            <select id="sc-tz" className="select" value={timezone} onChange={(e) => setTimezone(e.target.value)}>
              <option value="local">Agent local time</option>
              {offsetOptions.map((o) => (
                <option key={o} value={String(o)}>{utcOffsetLabel(o)}</option>
              ))}
            </select>
          </Field>
        )}
        <Field label="Status">
          <div className="toggle-inline">
            <Toggle checked={enabled} onChange={setEnabled} label="Schedule enabled" />
            <span>{enabled ? 'Enabled — runs on schedule' : 'Paused'}</span>
          </div>
        </Field>
      </div>
    </Modal>
  );
}

export function ScanCenterPage() {
  const { api, route, navigate, features, toast } = useApp();
  const tab: SubTab = route.sub === 'profiles' ? 'profiles' : route.sub === 'schedules' ? 'schedules' : 'scans';

  const [profiles, setProfiles] = useState<ScanProfile[]>([]);
  const [scans, setScans] = useState<ScanRecord[]>([]);
  const [schedules, setSchedules] = useState<Schedule[]>([]);
  const [defaultProfileId, setDefaultProfileId] = useState('balanced');
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const loadedOnce = useRef(false);

  const [selectedProfileId, setSelectedProfileId] = useState('balanced');
  const [targetInput, setTargetInput] = useState('');
  const [customize, setCustomize] = useState(false);
  const [draft, setDraft] = useState<ScanProfile | null>(null);
  const [starting, setStarting] = useState(false);

  const [profileModal, setProfileModal] = useState<{ initial: ScanProfile; isNew: boolean } | null>(null);
  const [deleteProfile, setDeleteProfile] = useState<ScanProfile | null>(null);
  const [deleteBusy, setDeleteBusy] = useState(false);
  const [deleteScan, setDeleteScan] = useState<ScanRecord | null>(null);
  const [deleteScanBusy, setDeleteScanBusy] = useState(false);
  const [scheduleModal, setScheduleModal] = useState<{ initial: Schedule | null } | null>(null);
  const [deleteSchedule, setDeleteSchedule] = useState<Schedule | null>(null);
  const [deleteScheduleBusy, setDeleteScheduleBusy] = useState(false);
  const [cancelling, setCancelling] = useState<string | null>(null);
  const userPickedProfile = useRef(false);

  const load = useCallback(
    async (initial = false) => {
      if (initial) setLoading(true);
      try {
        const [p, s, g] = await Promise.all([
          api<ScanProfile[]>('/profiles'),
          api<ScanRecord[]>('/scans'),
          api<GeneralSettings>('/settings/general'),
        ]);
        let sch: Schedule[] = [];
        if (features.schedules) {
          try {
            sch = await api<Schedule[]>('/schedules');
          } catch {
            sch = [];
          }
        }
        setProfiles(p);
        setScans(s);
        setSchedules(sch);
        setDefaultProfileId(g.default_profile);
        setSelectedProfileId((cur) => {
          if (userPickedProfile.current && p.some((x) => x.id === cur)) return cur;
          if (p.some((x) => x.id === g.default_profile)) return g.default_profile;
          if (p.some((x) => x.id === cur)) return cur;
          return p[0]?.id || cur;
        });
        setError(null);
        loadedOnce.current = true;
      } catch (err) {
        if (!loadedOnce.current) setError(errorMessage(err));
      } finally {
        if (initial) setLoading(false);
      }
    },
    [api, features.schedules],
  );

  useEffect(() => {
    void load(true);
  }, [load]);

  useLiveRefresh(() => void load(false));

  const activeScan = useMemo(() => scans.find((s) => s.status === 'running' || s.status === 'queued'), [scans]);

  useEffect(() => {
    if (!activeScan) return;
    const tick = window.setInterval(() => {
      api<ScanRecord[]>('/scans')
        .then((s) => setScans(s))
        .catch(() => {});
    }, 1000);
    return () => window.clearInterval(tick);
  }, [activeScan?.id, api]);

  const selectedProfile = profiles.find((p) => p.id === selectedProfileId) || profiles[0] || null;
  const effectiveProfile = customize && draft ? draft : selectedProfile;
  const parsedTargets = useMemo(() => parseTargets(targetInput), [targetInput]);

  const pickProfile = (p: ScanProfile) => {
    userPickedProfile.current = true;
    setSelectedProfileId(p.id);
    setCustomize(false);
    setDraft(null);
  };

  const toggleCustomize = () => {
    if (customize) {
      setCustomize(false);
      setDraft(null);
      return;
    }
    const base = selectedProfile;
    if (!base) return;
    setDraft({
      ...base,
      id: '',
      builtin: false,
      name: base.name,
      kind: base.kind === 'custom' ? 'custom' : base.kind,
    });
    setCustomize(true);
  };

  const startScan = async () => {
    if (!effectiveProfile) {
      toast('Choose a scan profile first', 'error');
      return;
    }
    setStarting(true);
    try {
      const body: Record<string, unknown> = { targets: parsedTargets };
      if (customize && draft) {
        body.profile = { ...draft, id: '' };
      } else {
        body.profile_id = selectedProfileId;
      }
      const record = await api<ScanRecord>('/scans', { method: 'POST', json: body });
      toast(`${record.profile_name} started`, 'success');
      await load(false);
    } catch (err) {
      toast(errorMessage(err), 'error');
    } finally {
      setStarting(false);
    }
  };

  const cancelScan = async (id: string) => {
    setCancelling(id);
    try {
      await api(`/scans/${encodeURIComponent(id)}/cancel`, { method: 'POST' });
      toast('Cancelling scan…', 'info');
      await load(false);
    } catch (err) {
      toast(errorMessage(err), 'error');
    } finally {
      setCancelling(null);
    }
  };

  const confirmDeleteScan = async () => {
    if (!deleteScan) return;
    setDeleteScanBusy(true);
    try {
      await api(`/scans/${encodeURIComponent(deleteScan.id)}`, { method: 'DELETE' });
      toast('Scan removed from history', 'success');
      setDeleteScan(null);
      await load(false);
    } catch (err) {
      toast(errorMessage(err), 'error');
    } finally {
      setDeleteScanBusy(false);
    }
  };

  const confirmDeleteProfile = async () => {
    if (!deleteProfile) return;
    setDeleteBusy(true);
    try {
      await api(`/profiles/${encodeURIComponent(deleteProfile.id)}`, { method: 'DELETE' });
      toast('Custom profile deleted', 'success');
      if (selectedProfileId === deleteProfile.id) {
        userPickedProfile.current = false;
        setSelectedProfileId(defaultProfileId);
      }
      if (customize && draft?.name === deleteProfile.name) {
        setCustomize(false);
        setDraft(null);
      }
      setDeleteProfile(null);
      await load(false);
    } catch (err) {
      toast(errorMessage(err), 'error');
    } finally {
      setDeleteBusy(false);
    }
  };

  const toggleSchedule = async (s: Schedule, enabled: boolean) => {
    try {
      const updated = await api<Schedule>(`/schedules/${encodeURIComponent(s.id)}`, { method: 'PATCH', json: { enabled } });
      setSchedules((list) => list.map((x) => (x.id === s.id ? updated : x)));
      toast(enabled ? 'Schedule resumed' : 'Schedule paused', 'success');
    } catch (err) {
      toast(errorMessage(err), 'error');
      await load(false);
    }
  };

  const confirmDeleteSchedule = async () => {
    if (!deleteSchedule) return;
    setDeleteScheduleBusy(true);
    try {
      await api(`/schedules/${encodeURIComponent(deleteSchedule.id)}`, { method: 'DELETE' });
      toast('Schedule deleted', 'success');
      setDeleteSchedule(null);
      await load(false);
    } catch (err) {
      toast(errorMessage(err), 'error');
    } finally {
      setDeleteScheduleBusy(false);
    }
  };

  const activeElapsed = activeScan
    ? formatDuration(Date.now() - (activeScan.started_at || activeScan.created_at))
    : '';

  if (loading && profiles.length === 0) {
    return (
      <div className="page">
        <PageHeader title="Scan center" subtitle="Choose how to look at your network." />
        <LoadingBlock label="Loading scan profiles…" />
      </div>
    );
  }

  if (error && profiles.length === 0) {
    return (
      <div className="page">
        <PageHeader title="Scan center" subtitle="Choose how to look at your network." />
        <ErrorBox message={error} onRetry={() => void load(true)} />
      </div>
    );
  }

  return (
    <div className="page scans-page">
      <PageHeader
        title="Scan center"
        subtitle="Run scans, tune how they work, and put them on a schedule."
        actions={
          tab === 'profiles' ? (
            <button type="button" className="btn btn-primary" onClick={() => setProfileModal({ initial: emptyProfile(), isNew: true })}>
              <Plus size={16} /> New profile
            </button>
          ) : tab === 'schedules' && features.schedules ? (
            <button type="button" className="btn btn-primary" onClick={() => setScheduleModal({ initial: null })} disabled={!profiles.length}>
              <Plus size={16} /> New schedule
            </button>
          ) : (
            <button type="button" className="btn btn-secondary" onClick={() => void load(false)}>
              <RefreshCw size={15} /> Refresh
            </button>
          )
        }
      />

      <div className="tabs">
        <button type="button" className={cx('tab', tab === 'scans' && 'is-active')} onClick={() => navigate('scans')}>
          <Radar size={16} /> New scan &amp; history
        </button>
        <button type="button" className={cx('tab', tab === 'profiles' && 'is-active')} onClick={() => navigate('scans', 'profiles')}>
          <SlidersHorizontal size={16} /> Profiles
        </button>
        <button
          type="button"
          className={cx('tab', tab === 'schedules' && 'is-active')}
          onClick={() => navigate('scans', 'schedules')}
        >
          <Repeat size={16} /> Schedules {!features.schedules && <span className="tab-lock">off</span>}
        </button>
      </div>

      {tab === 'scans' && (
        <>
          <section className="card scan-builder">
            <div className="builder-step">
              <div className="step-head">
                <span className="step-num">1</span>
                <div>
                  <h2>Pick a scan type</h2>
                  <p>Every profile balances speed, noise and detail differently.</p>
                </div>
              </div>
              <div className="profile-pick-grid">
                {profiles.map((p) => {
                  const Icon = kindIcon(p.kind);
                  const active = !customize && selectedProfileId === p.id;
                  return (
                    <button
                      key={p.id}
                      type="button"
                      className={cx('profile-pick', active && 'is-active')}
                      onClick={() => pickProfile(p)}
                      aria-pressed={active}
                    >
                      <span className="profile-pick-top">
                        <span className="profile-pick-icon"><Icon size={18} /></span>
                        <span className="profile-pick-name">{p.name}</span>
                        <span className="profile-pick-check">{active ? <Check size={14} /> : null}</span>
                      </span>
                      <span className="profile-pick-desc">{p.description || 'Custom scan profile.'}</span>
                      <span className="profile-pick-meta">
                        <Badge tone="neutral">{kindLabel(p.kind)}</Badge>
                        <Badge tone="neutral">{p.ports === 'none' ? 'no ports' : p.ports}</Badge>
                        {!p.builtin && <Badge tone="violet">Custom</Badge>}
                      </span>
                    </button>
                  );
                })}
                <button type="button" className="profile-pick profile-pick-add" onClick={() => navigate('scans', 'profiles')}>
                  <Plus size={20} />
                  <span>Create a custom profile</span>
                  <small>Full control over ports, timing and discovery methods.</small>
                </button>
              </div>
            </div>

            <div className="builder-step">
              <div className="step-head">
                <span className="step-num">2</span>
                <div>
                  <h2>Where should it scan?</h2>
                  <p>Leave empty to scan this network automatically. Or name specific IPs, ranges or hostnames.</p>
                </div>
              </div>
              <div className="target-row">
                <div className="input-wrap">
                  <input
                    className="input mono has-trailing"
                    value={targetInput}
                    onChange={(e) => setTargetInput(e.target.value)}
                    placeholder="Auto — this local network"
                    aria-label="Scan targets"
                    spellCheck={false}
                  />
                  {targetInput && (
                    <button type="button" className="input-icon-btn" onClick={() => setTargetInput('')} aria-label="Clear targets" title="Clear targets">
                      <X size={15} />
                    </button>
                  )}
                </div>
                <button
                  type="button"
                  className={cx('btn btn-secondary', !targetInput.trim() && 'btn-active-soft')}
                  onClick={() => setTargetInput('')}
                  title="Let Lantern pick the local network"
                >
                  Auto
                </button>
              </div>
              {parsedTargets.length > 0 ? (
                <div className="target-preview">
                  <span className="muted">Will scan:</span>
                  {parsedTargets.map((t) => (
                    <Badge key={t} tone="info">{t}</Badge>
                  ))}
                </div>
              ) : (
                <p className="section-hint">
                  Auto mode uses your default interface and scans your full local network when it fits the profile host limit. Larger networks narrow to a /24 around this machine. A single device in the target box scans just that device.
                </p>
              )}
            </div>

            {features.advanced_scan_options && selectedProfile && (
              <div className="builder-advanced">
                <button type="button" className="link-btn" onClick={toggleCustomize}>
                  <SlidersHorizontal size={15} /> {customize ? 'Stop fine-tuning' : 'Fine-tune this run'}
                </button>
                {customize && draft && (
                  <div className="fine-tune-panel">
                    <div className="form-grid">
                      <Field label="Ports" htmlFor="ft-ports" hint="top:N, none, or a list like 22,80,8000-8010.">
                        <input
                          id="ft-ports"
                          className="input mono"
                          value={draft.ports}
                          onChange={(e) => setDraft({ ...draft, ports: e.target.value })}
                          spellCheck={false}
                        />
                      </Field>
                      <Field label="Host timeout (ms)" htmlFor="ft-timeout">
                        <input
                          id="ft-timeout"
                          type="number"
                          className="input"
                          min={100}
                          max={10000}
                          step={50}
                          value={draft.timeout_ms}
                          onChange={(e) => setDraft({ ...draft, timeout_ms: Number(e.target.value) || 500 })}
                        />
                      </Field>
                    </div>
                    <div className="preset-row">
                      {PORT_PRESETS.map((p) => (
                        <button
                          key={p.value}
                          type="button"
                          className={cx('filter-chip sm', draft.ports.trim() === p.value && 'is-active')}
                          onClick={() => setDraft({ ...draft, ports: p.value })}
                        >
                          {p.label}
                        </button>
                      ))}
                    </div>
                    <div className="fine-tune-flags">
                      {PROFILE_FLAG_FIELDS.map((f) => (
                        <button
                          key={String(f.key)}
                          type="button"
                          className={cx('flag-chip', Boolean(draft[f.key]) && 'is-on')}
                          onClick={() => setDraft({ ...draft, [f.key]: !draft[f.key] })}
                          title={f.hint}
                          aria-pressed={Boolean(draft[f.key])}
                        >
                          {Boolean(draft[f.key]) ? <Check size={13} /> : <X size={13} />}
                          {f.label}
                        </button>
                      ))}
                    </div>
                    <div className="fine-tune-foot">
                      <span className="section-hint">Fine-tuned settings apply to this run only.</span>
                      <button
                        type="button"
                        className="btn btn-secondary btn-xs"
                        onClick={() => setProfileModal({ initial: { ...draft, id: '', name: `${draft.name.replace(/^Copy of /, '')} (custom)`.slice(0, 64) }, isNew: true })}
                      >
                        <Plus size={13} /> Save as a custom profile
                      </button>
                    </div>
                  </div>
                )}
              </div>
            )}

            <div className="builder-footer">
              <div className="builder-summary">
                {effectiveProfile ? (
                  <>
                    <strong>{effectiveProfile.name}</strong>
                    <span>
                      {parsedTargets.length ? parsedTargets.join(', ') : 'auto target'} · {effectiveProfile.ports === 'none' ? 'no port scan' : `${effectiveProfile.ports} ports`}
                    </span>
                  </>
                ) : (
                  <span>Choose a scan type to begin.</span>
                )}
              </div>
              <button
                type="button"
                className="btn btn-primary btn-lg"
                onClick={() => void startScan()}
                disabled={starting || !!activeScan || !effectiveProfile}
              >
                {starting ? <Spinner size={17} /> : <Play size={17} />}
                {activeScan ? 'A scan is already running' : customize ? 'Run fine-tuned scan' : 'Start scan'}
              </button>
            </div>
          </section>

          {activeScan && (
            <section className="card active-scan-card">
              <div className="active-scan-top">
                <span className="active-scan-icon"><Radar size={22} /></span>
                <div className="active-scan-title">
                  <h2>{activeScan.profile_name}</h2>
                  <p>
                    {activeScan.targets.length ? activeScan.targets.join(', ') : 'Automatic local network'} · started {formatRelative(activeScan.started_at || activeScan.created_at)}
                  </p>
                </div>
                <div className="active-scan-actions">
                  <MiniRing percent={activeScan.progress.percent} size={48} thickness={5}>
                    <span className="mono">{Math.round(activeScan.progress.percent)}%</span>
                  </MiniRing>
                  <button
                    type="button"
                    className="btn btn-secondary btn-sm"
                    onClick={() => void cancelScan(activeScan.id)}
                    disabled={cancelling === activeScan.id}
                  >
                    {cancelling === activeScan.id ? <Spinner size={13} /> : <Square size={13} />} Cancel
                  </button>
                </div>
              </div>
              <div className="progress-track big">
                <div className="progress-fill" style={{ width: `${Math.max(activeScan.progress.percent, 2)}%` }} />
              </div>
              <div className="active-scan-meta">
                <Badge tone="info">{phaseLabel(activeScan.progress.phase)}</Badge>
                <span className="active-scan-msg">{activeScan.progress.message || 'Starting…'}</span>
              </div>
              <div className="active-scan-stats">
                <div>
                  <small>Hosts found</small>
                  <strong>{activeScan.progress.hosts_found}{activeScan.progress.hosts_total ? ` / ${activeScan.progress.hosts_total}` : ''}</strong>
                </div>
                <div>
                  <small>Open ports</small>
                  <strong>{activeScan.progress.open_ports}</strong>
                </div>
                <div>
                  <small>Elapsed</small>
                  <strong>{activeElapsed}</strong>
                </div>
                <div>
                  <small>Status</small>
                  <strong>{statusLabel(activeScan.status)}</strong>
                </div>
              </div>
            </section>
          )}

          <section className="card scan-history-card">
            <div className="card-head compact">
              <div>
                <h2>Scan history</h2>
                <p>The most recent scans, newest first.</p>
              </div>
              <span className="muted small">Results stay on this agent</span>
            </div>
            {scans.length === 0 ? (
              <EmptyState
                icon={<Radar size={24} />}
                title="No scans yet"
                text="Pick a scan type above, then press Start scan. Results appear here and in your device list."
              />
            ) : (
              <div className="table-scroll">
                <table className="data-table scan-table">
                  <thead>
                    <tr>
                      <th>Scan</th>
                      <th>Targets</th>
                      <th>Started</th>
                      <th>Devices</th>
                      <th>Status</th>
                      <th>Duration</th>
                      <th aria-label="Actions" />
                    </tr>
                  </thead>
                  <tbody>
                    {scans.map((s) => {
                      const duration =
                        s.finished_at && s.started_at
                          ? s.finished_at - s.started_at
                          : s.status === 'running'
                            ? Date.now() - (s.started_at || s.created_at)
                            : null;
                      return (
                        <tr key={s.id}>
                          <td>
                            <div className="scan-name-cell">
                              <strong>{s.profile_name}</strong>
                              <small>
                                <Badge tone="neutral">{kindLabel(s.kind)}</Badge> by {s.triggered_by.startsWith('user:') ? s.triggered_by.slice(5) : s.triggered_by}
                              </small>
                              {s.error && <span className="scan-error">{s.error}</span>}
                            </div>
                          </td>
                          <td>
                            {s.targets.length ? (
                              <span className="mono small-mono">{s.targets.slice(0, 3).join(', ')}{s.targets.length > 3 ? ` +${s.targets.length - 3}` : ''}</span>
                            ) : (
                              <span className="muted">Auto (local)</span>
                            )}
                          </td>
                          <td title={formatDateTime(s.started_at || s.created_at)}>{formatRelative(s.started_at || s.created_at)}</td>
                          <td>
                            <span className="scan-counts">
                              <strong>{s.devices_found}</strong> found
                              {s.devices_new > 0 && <Badge tone="accent">+{s.devices_new} new</Badge>}
                            </span>
                          </td>
                          <td>
                            <StatusBadge status={s.status} />
                          </td>
                          <td>{formatDuration(duration)}</td>
                          <td>
                            <div className="row-actions">
                              {(s.status === 'running' || s.status === 'queued') ? (
                                <button
                                  type="button"
                                  className="icon-btn danger-hover"
                                  title="Cancel scan"
                                  aria-label="Cancel scan"
                                  onClick={() => void cancelScan(s.id)}
                                  disabled={cancelling === s.id}
                                >
                                  {cancelling === s.id ? <Spinner size={14} /> : <Square size={14} />}
                                </button>
                              ) : (
                                <button
                                  type="button"
                                  className="icon-btn danger-hover"
                                  title="Delete from history"
                                  aria-label="Delete scan from history"
                                  onClick={() => setDeleteScan(s)}
                                >
                                  <Trash2 size={15} />
                                </button>
                              )}
                            </div>
                          </td>
                        </tr>
                      );
                    })}
                  </tbody>
                </table>
              </div>
            )}
          </section>
        </>
      )}

      {tab === 'profiles' && (
        <>
          <div className="info-strip">
            <SlidersHorizontal size={16} />
            <span>
              Built-in profiles can be duplicated but not changed. Custom profiles can use any combination of ports, timing, targets and discovery methods. Your default profile is <strong>{profiles.find((p) => p.id === defaultProfileId)?.name || defaultProfileId}</strong> — change it in Settings → General.
            </span>
          </div>
          <div className="profile-card-grid">
            {profiles.map((p) => {
              const Icon = kindIcon(p.kind);
              const isDefault = p.id === defaultProfileId;
              return (
                <article key={p.id} className="card profile-card">
                  <div className="profile-card-head">
                    <span className="profile-card-icon"><Icon size={19} /></span>
                    <div className="profile-card-title">
                      <h3>{p.name}</h3>
                      <div className="profile-card-badges">
                        <Badge tone="neutral">{kindLabel(p.kind)}</Badge>
                        {p.builtin ? <Badge tone="info">Built-in</Badge> : <Badge tone="violet">Custom</Badge>}
                        {isDefault && <Badge tone="success">Default</Badge>}
                      </div>
                    </div>
                  </div>
                  <p className="profile-card-desc">{p.description || 'Custom scan profile.'}</p>
                  <div className="profile-specs">
                    <span><small>Ports</small><strong className="mono" title={p.ports === 'none' ? 'No port scan' : p.ports}>{p.ports === 'none' ? 'No port scan' : p.ports}</strong></span>
                    <span><small>Target</small><strong className="mono">{p.target || 'Auto'}</strong></span>
                    <span><small>Timeout</small><strong>{p.timeout_ms} ms</strong></span>
                    <span><small>Parallel</small><strong>{p.concurrency}</strong></span>
                  </div>
                  <div className="profile-methods">
                    {PROFILE_FLAG_FIELDS.map((f) => (
                      <span key={String(f.key)} className={cx('method-pill', Boolean(p[f.key]) && 'is-on')}>
                        {Boolean(p[f.key]) ? <Check size={11} /> : <X size={11} />}
                        {f.label}
                      </span>
                    ))}
                  </div>
                  <div className="profile-card-actions">
                    <button
                      type="button"
                      className="btn btn-primary btn-sm"
                      onClick={() => {
                        pickProfile(p);
                        navigate('scans');
                      }}
                    >
                      <Play size={14} /> Use
                    </button>
                    <button
                      type="button"
                      className="btn btn-secondary btn-sm"
                      onClick={() => setProfileModal({ initial: { ...p, id: '', name: `Copy of ${p.name}`.slice(0, 64), builtin: false }, isNew: true })}
                    >
                      <Copy size={14} /> Duplicate
                    </button>
                    {!p.builtin && (
                      <>
                        <button
                          type="button"
                          className="btn btn-secondary btn-sm"
                          onClick={() => setProfileModal({ initial: p, isNew: false })}
                        >
                          <Pencil size={14} /> Edit
                        </button>
                        <button
                          type="button"
                          className="icon-btn danger-hover push-right"
                          title="Delete profile"
                          aria-label={`Delete profile ${p.name}`}
                          onClick={() => setDeleteProfile(p)}
                        >
                          <Trash2 size={15} />
                        </button>
                      </>
                    )}
                  </div>
                </article>
              );
            })}
          </div>
        </>
      )}

      {tab === 'schedules' && (
        <>
          {!features.schedules ? (
            <FeatureOff
              title="Scheduled scans are turned off"
              message="Enable the “Scheduled scans” feature flag to run scans automatically on a repeating interval."
            />
          ) : schedules.length === 0 ? (
            <div className="card">
              <EmptyState
                icon={<Repeat size={26} />}
                title="No schedules yet"
                text="Automatically scan your network every few hours to spot new devices and catch outages early."
                action={
                  <button type="button" className="btn btn-primary" onClick={() => setScheduleModal({ initial: null })}>
                    <Plus size={16} /> Create a schedule
                  </button>
                }
              />
            </div>
          ) : (
            <div className="schedule-grid">
              {schedules.map((s) => {
                const isSpeed = s.kind === 'speedtest';
                return (
                  <article key={s.id} className={cx('card schedule-card', !s.enabled && 'is-paused')}>
                    <div className="schedule-head">
                      <span className="schedule-icon">{isSpeed ? <Gauge size={19} /> : <Clock size={19} />}</span>
                      <div className="schedule-title">
                        <h3>{s.name}</h3>
                        <p>{scheduleSummary(s, profiles)}</p>
                      </div>
                      <Toggle checked={s.enabled} onChange={(v) => void toggleSchedule(s, v)} label={`Enable schedule ${s.name}`} />
                    </div>
                    <dl className="schedule-facts">
                      <div>
                        <dt>{isSpeed ? 'Task' : 'Target'}</dt>
                        <dd className={isSpeed ? undefined : 'mono'}>{isSpeed ? 'Speed test' : s.target || 'Auto (local network)'}</dd>
                      </div>
                      <div>
                        <dt>Next run</dt>
                        <dd>{s.enabled && s.next_run_at ? `${formatRelative(s.next_run_at)} · ${formatDateTime(s.next_run_at)}` : 'Paused'}</dd>
                      </div>
                      <div>
                        <dt>Last run</dt>
                        <dd>{s.last_run_at ? `${formatRelative(s.last_run_at)} · ${formatDateTime(s.last_run_at)}` : 'Not run yet'}</dd>
                      </div>
                    </dl>
                    <div className="schedule-actions">
                      <button type="button" className="btn btn-secondary btn-sm" onClick={() => setScheduleModal({ initial: s })}>
                        <Pencil size={14} /> Edit
                      </button>
                      <button type="button" className="btn btn-danger-soft btn-sm" onClick={() => setDeleteSchedule(s)}>
                        <Trash2 size={14} /> Delete
                      </button>
                    </div>
                  </article>
                );
              })}
            </div>
          )}
        </>
      )}

      {profileModal && (
        <ProfileEditorModal
          initial={profileModal.initial}
          isNew={profileModal.isNew}
          onClose={() => setProfileModal(null)}
          onSaved={() => load(false)}
        />
      )}
      {scheduleModal && (
        <ScheduleModal
          initial={scheduleModal.initial}
          profiles={profiles}
          onClose={() => setScheduleModal(null)}
          onSaved={() => load(false)}
        />
      )}

      <ConfirmDialog
        open={!!deleteProfile}
        title={`Delete “${deleteProfile?.name || ''}”?`}
        message="This custom profile will be removed. Scans already in your history are not affected. Schedules that use it will need a different profile."
        confirmLabel="Delete profile"
        danger
        busy={deleteBusy}
        onConfirm={() => void confirmDeleteProfile()}
        onClose={() => setDeleteProfile(null)}
      />
      <ConfirmDialog
        open={!!deleteScan}
        title="Delete this scan from history?"
        message="The scan record is removed, but devices it discovered stay in your device list."
        confirmLabel="Delete scan"
        danger
        busy={deleteScanBusy}
        onConfirm={() => void confirmDeleteScan()}
        onClose={() => setDeleteScan(null)}
      />
      <ConfirmDialog
        open={!!deleteSchedule}
        title={`Delete schedule “${deleteSchedule?.name || ''}”?`}
        message="No more scans will run automatically from this schedule."
        confirmLabel="Delete schedule"
        danger
        busy={deleteScheduleBusy}
        onConfirm={() => void confirmDeleteSchedule()}
        onClose={() => setDeleteSchedule(null)}
      />

      <span className="sr-only" aria-live="polite">{activeScan ? `Scan ${activeScan.progress.percent} percent complete` : ''}</span>
    </div>
  );
}
