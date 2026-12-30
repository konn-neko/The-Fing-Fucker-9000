import { useCallback, useEffect, useMemo, useRef, useState, type FormEvent } from 'react';
import {
  Check,
  Cloud,
  Code2,
  Copy,
  Database,
  Download,
  ExternalLink,
  FileJson,
  Info,
  KeyRound,
  Lock,
  Palette,
  Plus,
  RotateCcw,
  Save,
  Settings2,
  ShieldCheck,
  SlidersHorizontal,
  Smartphone,
  Sparkles,
  Trash2,
  TriangleAlert,
  Upload,
  X,
  type LucideIcon,
} from 'lucide-react';
import { useApp, useLiveRefresh } from '../context';
import type {
  ApiSessionInfo,
  ApiTokenInfo,
  FeatureFlags,
  GeneralSettings,
  ImportResult,
  RelayStatus,
  ScanProfile,
  SystemMeta,
} from '../types';
import { errorMessage } from '../api';
import { androidBridge } from '../android';
import {
  ACCENTS,
  DEFAULT_APPEARANCE,
  type Appearance,
  type BackgroundPref,
  type CardsPref,
  type DensityPref,
  type FontPref,
  type MotionPref,
  type RadiusPref,
  type SidebarPref,
  type ThemePref,
} from '../appearance';
import { cx, downloadBlob, formatDateTime, formatRelative, formatUptime } from '../utils';
import {
  Badge,
  ConfirmDialog,
  CopyButton,
  ErrorBox,
  Field,
  LoadingBlock,
  PageHeader,
  Segmented,
  Spinner,
  Toggle,
} from '../components/Common';
import { BrandMark } from '../components/BrandMark';

type SettingsTab = 'appearance' | 'features' | 'general' | 'security' | 'relay' | 'about';

// ===========================================================================
// Appearance
// ===========================================================================

const PRESETS: { key: string; label: string; bg: string; panel: string; accent: string; patch: Partial<Appearance> }[] = [
  {
    key: 'daylight',
    label: 'Daylight',
    bg: '#f3f1ec',
    panel: '#ffffff',
    accent: '#0d9488',
    patch: { theme: 'light', accent: '#0d9488', radius: 'soft', density: 'comfortable', font_scale: 'medium', background: 'glow', cards: 'elevated' },
  },
  {
    key: 'midnight',
    label: 'Midnight',
    bg: '#070c18',
    panel: '#101829',
    accent: '#5b5bd6',
    patch: { theme: 'midnight', accent: '#5b5bd6', radius: 'soft', density: 'comfortable', font_scale: 'medium', background: 'glow', cards: 'elevated' },
  },
  {
    key: 'forest',
    label: 'Forest dusk',
    bg: '#0c1211',
    panel: '#131c1a',
    accent: '#5f9e2f',
    patch: { theme: 'dark', accent: '#5f9e2f', radius: 'round', density: 'comfortable', font_scale: 'medium', background: 'glow', cards: 'elevated' },
  },
  {
    key: 'terminal',
    label: 'Terminal',
    bg: '#0a0d0c',
    panel: '#111614',
    accent: '#d98a1a',
    patch: { theme: 'dark', accent: '#d98a1a', radius: 'sharp', density: 'compact', font_scale: 'small', background: 'grid', cards: 'flat' },
  },
];

const THEME_OPTIONS: { value: ThemePref; label: string; hint: string }[] = [
  { value: 'system', label: 'System', hint: 'Follows your device setting' },
  { value: 'light', label: 'Daylight', hint: 'Warm, bright and airy' },
  { value: 'dark', label: 'Dusk', hint: 'Deep green-black' },
  { value: 'midnight', label: 'Midnight', hint: 'Blue-black and calm' },
];

function AppearanceTab() {
  const { appearance, setAppearance, toast, features } = useApp();
  const set = <K extends keyof Appearance>(key: K, value: Appearance[K]) => setAppearance({ ...appearance, [key]: value });
  const hexOk = /^#[0-9a-fA-F]{6}$/.test(appearance.accent);
  const applyPreset = (p: (typeof PRESETS)[number]) => {
    setAppearance({ ...appearance, ...p.patch });
    toast(`${p.label} look applied`, 'success');
  };
  const reset = () => {
    setAppearance({ ...DEFAULT_APPEARANCE });
    toast('Appearance reset to defaults', 'success');
  };

  return (
    <div className="appearance-layout">
      <div className="appearance-main">
        <section className="card settings-card">
          <div className="settings-card-head">
            <div>
              <h2>Look &amp; feel</h2>
              <p>Start from a preset, then fine-tune anything below.</p>
            </div>
          </div>
          <div className="preset-row">
            {PRESETS.map((p) => (
              <button key={p.key} type="button" className="preset-btn" onClick={() => applyPreset(p)} title={`Apply ${p.label}`}>
                <span className="preset-swatch" style={{ background: p.bg }}>
                  <span style={{ background: p.panel }} />
                  <span style={{ background: p.accent }} />
                </span>
                {p.label}
              </button>
            ))}
            <button type="button" className="btn btn-ghost btn-sm push-right" onClick={reset}>
              <RotateCcw size={14} /> Reset
            </button>
          </div>
        </section>

        <section className="card settings-card">
          <div className="settings-card-head">
            <div>
              <h2>Theme</h2>
              <p>Pick one of four moods, or follow the operating system.</p>
            </div>
          </div>
          <div className="theme-options">
            {THEME_OPTIONS.map((t) => (
              <button
                key={t.value}
                type="button"
                className={cx('theme-option', appearance.theme === t.value && 'is-active')}
                onClick={() => set('theme', t.value)}
                aria-pressed={appearance.theme === t.value}
              >
                <span className={`theme-preview tp-${t.value}`}>
                  <span className="tp-panel" />
                  <span className="tp-accent" />
                  <span className="tp-line" />
                </span>
                <span className="theme-option-text">
                  <strong>{t.label}{appearance.theme === t.value && <Check size={13} />}</strong>
                  <small>{t.hint}</small>
                </span>
              </button>
            ))}
          </div>
        </section>

        {features.advanced_scan_options !== undefined && (
          <section className="card settings-card">
            <div className="settings-card-head">
              <div>
                <h2>Accent colour</h2>
                <p>Used for buttons, highlights, charts and focus rings.</p>
              </div>
            </div>
            <div className="accent-row">
              {ACCENTS.map((a) => (
                <button
                  key={a.key}
                  type="button"
                  className={cx('accent-swatch', appearance.accent.toLowerCase() === a.color.toLowerCase() && 'is-active')}
                  style={{ background: a.color }}
                  onClick={() => set('accent', a.color)}
                  title={a.label}
                  aria-label={`${a.label} accent`}
                  aria-pressed={appearance.accent.toLowerCase() === a.color.toLowerCase()}
                >
                  {appearance.accent.toLowerCase() === a.color.toLowerCase() && <Check size={16} />}
                </button>
              ))}
              <label className="accent-custom" title="Pick any custom colour">
                <input type="color" value={hexOk ? appearance.accent : '#0d9488'} onChange={(e) => set('accent', e.target.value)} aria-label="Custom accent colour" />
                <span>Custom</span>
              </label>
              <span className="accent-hex mono">{appearance.accent}</span>
            </div>
          </section>
        )}

        <section className="card settings-card">
          <div className="settings-card-head">
            <div>
              <h2>Shape, density &amp; type</h2>
              <p>Make the interface feel tighter or more spacious.</p>
            </div>
          </div>
          <div className="setting-rows">
            <div className="setting-row">
              <div><strong>Corner style</strong><small>How round cards, buttons and inputs are.</small></div>
              <Segmented<RadiusPref>
                value={appearance.radius}
                onChange={(v) => set('radius', v)}
                options={[
                  { value: 'sharp', label: 'Sharp' },
                  { value: 'soft', label: 'Soft' },
                  { value: 'round', label: 'Round' },
                ]}
              />
            </div>
            <div className="setting-row">
              <div><strong>Density</strong><small>Spacing inside cards, lists and tables.</small></div>
              <Segmented<DensityPref>
                value={appearance.density}
                onChange={(v) => set('density', v)}
                options={[
                  { value: 'comfortable', label: 'Comfortable' },
                  { value: 'compact', label: 'Compact' },
                ]}
              />
            </div>
            <div className="setting-row">
              <div><strong>Text size</strong><small>The base font size for the whole app.</small></div>
              <Segmented<FontPref>
                value={appearance.font_scale}
                onChange={(v) => set('font_scale', v)}
                options={[
                  { value: 'small', label: 'Small' },
                  { value: 'medium', label: 'Medium' },
                  { value: 'large', label: 'Large' },
                ]}
              />
            </div>
          </div>
        </section>

        <section className="card settings-card">
          <div className="settings-card-head">
            <div>
              <h2>Layout &amp; atmosphere</h2>
              <p>Backgrounds, cards, sidebar and motion.</p>
            </div>
          </div>
          <div className="setting-rows">
            <div className="setting-row">
              <div><strong>Background</strong><small>Soft colour glows, a faint technical grid, or plain.</small></div>
              <Segmented<BackgroundPref>
                value={appearance.background}
                onChange={(v) => set('background', v)}
                options={[
                  { value: 'glow', label: 'Glow' },
                  { value: 'grid', label: 'Grid' },
                  { value: 'plain', label: 'Plain' },
                ]}
              />
            </div>
            <div className="setting-row">
              <div><strong>Card style</strong><small>Elevated with soft shadows, flat, or outlined.</small></div>
              <Segmented<CardsPref>
                value={appearance.cards}
                onChange={(v) => set('cards', v)}
                options={[
                  { value: 'elevated', label: 'Elevated' },
                  { value: 'flat', label: 'Flat' },
                  { value: 'outline', label: 'Outlined' },
                ]}
              />
            </div>
            <div className="setting-row">
              <div><strong>Sidebar</strong><small>Full labels, or a slim icon rail on desktop.</small></div>
              <Segmented<SidebarPref>
                value={appearance.sidebar}
                onChange={(v) => set('sidebar', v)}
                options={[
                  { value: 'expanded', label: 'Expanded' },
                  { value: 'icons', label: 'Icons only' },
                ]}
              />
            </div>
            <div className="setting-row">
              <div><strong>Motion</strong><small>Animations and transitions. Reduced turns them off.</small></div>
              <Segmented<MotionPref>
                value={appearance.motion}
                onChange={(v) => set('motion', v)}
                options={[
                  { value: 'full', label: 'Full' },
                  { value: 'reduced', label: 'Reduced' },
                ]}
              />
            </div>
          </div>
        </section>

        <section className="card settings-card">
          <div className="settings-card-head">
            <div>
              <h2>Custom CSS</h2>
              <p>Advanced: add your own styles on top of Lantern. Applied instantly and stored only in this browser.</p>
            </div>
            <Code2 size={18} className="muted-icon" />
          </div>
          <textarea
            className="textarea mono css-editor"
            rows={7}
            spellCheck={false}
            value={appearance.custom_css}
            onChange={(e) => set('custom_css', e.target.value)}
            placeholder={':root {\n  /* Example: */\n}\n.card { /* your tweaks */ }'}
            aria-label="Custom CSS"
          />
          <div className="notes-foot">
            <span className="section-hint">Examples: <span className="mono">.card {'{'} box-shadow: none; {'}'}</span> · <span className="mono">h1 {'{'} letter-spacing: -0.04em; {'}'}</span></span>
            {appearance.custom_css && (
              <button type="button" className="btn btn-ghost btn-xs" onClick={() => set('custom_css', '')}>
                Clear CSS
              </button>
            )}
          </div>
        </section>
      </div>

      <aside className="appearance-side">
        <div className="card appearance-preview">
          <div className="preview-head">
            <span className="preview-brand">
              <BrandMark size={22} /> Lantern
            </span>
            <Badge tone="accent">Live preview</Badge>
          </div>
          <div className="preview-body">
            <div className="preview-nav">
              <span className="is-active"><span className="preview-dot" /> Dashboard</span>
              <span><span className="preview-dot" /> Devices</span>
              <span><span className="preview-dot" /> Scans</span>
            </div>
            <div className="preview-content">
              <h3>Living room network</h3>
              <p>12 devices · 9 online</p>
              <div className="preview-device">
                <span className="preview-device-icon"><Sparkles size={14} /></span>
                <div><strong>Living room TV</strong><small>192.168.1.24</small></div>
                <Badge tone="success">Online</Badge>
              </div>
              <div className="preview-device">
                <span className="preview-device-icon alt"><Sparkles size={14} /></span>
                <div><strong>Office printer</strong><small>192.168.1.31</small></div>
                <Badge tone="neutral">Idle</Badge>
              </div>
              <div className="preview-buttons">
                <span className="btn btn-primary btn-sm">Run scan</span>
                <span className="btn btn-secondary btn-sm">Details</span>
              </div>
            </div>
          </div>
          <p className="section-hint"><Sparkles size={13} /> The whole interface updates as you choose. Settings are saved in this browser.</p>
        </div>
      </aside>
    </div>
  );
}

// ===========================================================================
// Feature flags
// ===========================================================================

const FLAG_GROUPS: { title: string; icon: LucideIcon; blurb: string; flags: { key: string; label: string; desc: string }[] }[] = [
  {
    title: 'Discovery & scanning',
    icon: SlidersHorizontal,
    blurb: 'What scans are allowed to look at.',
    flags: [
      { key: 'mdns', label: 'mDNS / Bonjour', desc: 'Ask devices to announce services such as printers, speakers, TVs and Apple devices.' },
      { key: 'ssdp', label: 'SSDP / UPnP', desc: 'Discover UPnP media servers, smart TVs, routers and smart-home hubs.' },
      { key: 'netbios', label: 'NetBIOS', desc: 'Resolve Windows-style computer names and workgroups.' },
      { key: 'ping_sweep', label: 'ICMP ping sweep', desc: 'Find live hosts with echo requests. Off makes scans lean on ARP and TCP instead.' },
      { key: 'port_scanning', label: 'Port scanning', desc: 'Check TCP ports on discovered devices. Off skips all port and service checks; the port scan tool is controlled separately.' },
      { key: 'banner_grab', label: 'Service banners', desc: 'Read greetings from open ports to identify the software and version.' },
      { key: 'http_fingerprint', label: 'Web fingerprinting', desc: 'Fetch page titles and headers from web interfaces on discovered devices.' },
      { key: 'advanced_scan_options', label: 'Advanced scan options', desc: 'Show “Fine-tune this run” in the Scan center so one-off ports, timing and discovery tweaks can be made.' },
    ],
  },
  {
    title: 'Diagnostics & speed',
    icon: Sparkles,
    blurb: 'Tools the agent can run on demand.',
    flags: [
      { key: 'tool_ping', label: 'Ping tool', desc: 'Send ICMP echo requests to check if a host answers and measure latency.' },
      { key: 'tool_traceroute', label: 'Traceroute tool', desc: 'Follow the path packets take to a host, hop by hop.' },
      { key: 'tool_dns', label: 'DNS lookup tool', desc: 'Query A, AAAA, MX, TXT, NS and CNAME records.' },
      { key: 'tool_whois', label: 'WHOIS tool', desc: 'Look up domain registration and IP ownership records.' },
      { key: 'tool_portscan', label: 'Port scan tool', desc: 'Check open TCP ports on any host you name.' },
      { key: 'tool_wol', label: 'Wake-on-LAN', desc: 'Send magic packets from the device panel or the tools page.' },
      { key: 'speedtest', label: 'Speed test', desc: 'Measure download, upload, ping and jitter, and show the Speed test page.' },
      { key: 'stun', label: 'STUN / NAT diagnostics', desc: 'Detect public IP and NAT behaviour using STUN servers.' },
      { key: 'nat_mapping', label: 'NAT port mapping (UPnP / NAT-PMP)', desc: 'Let the agent ask the router to forward a port for self-hosted access.' },
    ],
  },
  {
    title: 'Automation & integrations',
    icon: Cloud,
    blurb: 'Things that run without you watching.',
    flags: [
      { key: 'schedules', label: 'Scheduled scans', desc: 'Run scans automatically on a repeating interval.' },
      { key: 'webhooks', label: 'Webhooks', desc: 'Deliver new-device and status events to your own HTTP endpoints.' },
      { key: 'prometheus', label: 'Prometheus metrics', desc: 'Expose GET /metrics for scraping when enabled.' },
      { key: 'cloud_relay', label: 'Cloud relay', desc: 'Allow an outbound tunnel to a Lantern relay so you can reach this agent from anywhere.' },
    ],
  },
  {
    title: 'Interface & views',
    icon: Palette,
    blurb: 'Extra visual views. Turning them off simplifies pages.',
    flags: [
      { key: 'dashboard_pulse', label: 'Dashboard network pulse', desc: 'The orbiting device map in the dashboard hero. Off shows a compact device chip list.' },
      { key: 'topology_map', label: 'Network map', desc: 'The gateway-and-device topology map on the Network overview.' },
    ],
  },
];

function FeaturesTab() {
  const { api, features, refreshBootstrap, toast } = useApp();
  const [pending, setPending] = useState<string[]>([]);
  const [bulkBusy, setBulkBusy] = useState<string | null>(null);

  const patch = async (body: Record<string, boolean>, busyKey: string, okMsg?: string) => {
    setPending((p) => (p.includes(busyKey) ? p : [...p, busyKey]));
    try {
      await api('/settings/features', { method: 'PATCH', json: body });
      await refreshBootstrap();
      if (okMsg) toast(okMsg, 'success');
    } catch (err) {
      toast(errorMessage(err), 'error');
      await refreshBootstrap().catch(() => {});
    } finally {
      setPending((p) => p.filter((k) => k !== busyKey));
    }
  };

  const allKeys = useMemo(() => FLAG_GROUPS.flatMap((g) => g.flags.map((f) => f.key)), []);
  const enabledCount = allKeys.filter((k) => features[k]).length;

  const enableAll = async () => {
    const body: Record<string, boolean> = {};
    for (const k of allKeys) body[k] = true;
    setBulkBusy('all');
    await patch(body, 'all', 'All feature flags enabled');
    setBulkBusy(null);
  };

  return (
    <div className="features-tab">
      <div className="info-strip">
        <SlidersHorizontal size={16} />
        <span>
          <strong>{enabledCount} of {allKeys.length}</strong> capabilities are enabled. Flags hide interface parts and are enforced by the agent API too — a disabled capability answers HTTP 403. Changes save immediately.
        </span>
        <button type="button" className="btn btn-secondary btn-sm" onClick={() => void enableAll()} disabled={!!bulkBusy || pending.length > 0 || enabledCount === allKeys.length}>
          {bulkBusy ? <Spinner size={13} /> : <Check size={14} />} Enable all
        </button>
      </div>
      {FLAG_GROUPS.map((group) => {
        const Icon = group.icon;
        const on = group.flags.filter((f) => features[f.key]).length;
        return (
          <section key={group.title} className="card settings-card">
            <div className="settings-card-head">
              <span className="settings-card-icon"><Icon size={18} /></span>
              <div>
                <h2>{group.title}</h2>
                <p>{group.blurb}</p>
              </div>
              <Badge tone="neutral" className="push-right">{on}/{group.flags.length} on</Badge>
            </div>
            <div className="flag-list">
              {group.flags.map((f) => {
                const busy = pending.includes(f.key);
                const value = !!features[f.key];
                return (
                  <div key={f.key} className="flag-row">
                    <div className="flag-text">
                      <strong>{f.label}<code className="flag-key">{f.key}</code></strong>
                      <small>{f.desc}</small>
                    </div>
                    <div className="flag-control">
                      {busy && <Spinner size={14} />}
                      <Toggle
                        checked={value}
                        disabled={busy || pending.length > 0}
                        onChange={(next) => void patch({ [f.key]: next }, f.key)}
                        label={f.label}
                      />
                    </div>
                  </div>
                );
              })}
            </div>
          </section>
        );
      })}
    </div>
  );
}

// ===========================================================================
// Android background service
// ===========================================================================

function AndroidBackgroundCard() {
  const { toast } = useApp();
  const bridge = androidBridge();
  const readState = useCallback(
    () => ({
      enabled: !!bridge?.isBackgroundEnabled(),
      running: !!bridge?.isBackgroundRunning(),
      notifications: bridge ? !!bridge.notificationsAllowed() : true,
      batteryExempt: bridge ? !!bridge.isBatteryOptimizationExempt() : true,
      exactAlarms: bridge ? !!bridge.isExactAlarmAllowed() : true,
    }),
    [bridge],
  );
  const [state, setState] = useState(readState);
  const refresh = useCallback(() => setState(readState()), [readState]);

  useEffect(() => {
    if (!bridge) return;
    // The Android side dispatches this event after service or permission changes.
    window.addEventListener('lantern:background', refresh);
    return () => window.removeEventListener('lantern:background', refresh);
  }, [bridge, refresh]);

  if (!bridge) return null;

  const toggle = (next: boolean) => {
    try {
      bridge.setBackgroundEnabled(next);
      toast(next ? 'Background running is on' : 'Background running is off', 'success');
    } catch (err) {
      toast(errorMessage(err), 'error');
    }
    refresh();
  };

  const allowBattery = () => {
    try {
      bridge.openBatteryOptimizationSettings();
    } catch (err) {
      toast(errorMessage(err), 'error');
    }
  };

  const allowExactAlarms = () => {
    try {
      bridge.openExactAlarmSettings();
    } catch (err) {
      toast(errorMessage(err), 'error');
    }
  };

  return (
    <section className="card settings-card">
      <div className="settings-card-head">
        <span className="settings-card-icon"><Smartphone size={18} /></span>
        <div>
          <h2>Background running</h2>
          <p>Keep scans and monitoring going when Lantern is not on screen.</p>
        </div>
        <Badge tone={state.running ? 'success' : 'neutral'} dot className="push-right">
          {state.running ? 'On' : 'Off'}
        </Badge>
      </div>
      <div className="setting-rows">
        <div className="setting-row">
          <div>
            <strong>Keep running in the background</strong>
            <small>Shows a notification while it is on. Scans and scheduled checks keep running when you switch apps or close Lantern.</small>
          </div>
          <Toggle checked={state.enabled} onChange={toggle} label="Keep running in the background" />
        </div>
        <div className="setting-row">
          <div>
            <strong>Battery optimisation</strong>
            <small>
              {state.batteryExempt
                ? 'Android lets Lantern keep running with the screen off.'
                : 'Limited: Android limits background work for Lantern.'}
            </small>
          </div>
          {state.batteryExempt ? (
            <Badge tone="success" dot>Allowed</Badge>
          ) : (
            <button type="button" className="btn btn-secondary btn-sm" onClick={allowBattery} aria-label="Allow battery optimisation">
              Allow
            </button>
          )}
        </div>
        <div className="setting-row">
          <div>
            <strong>Alarms &amp; reminders</strong>
            <small>
              {state.exactAlarms
                ? 'Scheduled scans can wake Lantern at their exact due time.'
                : 'Limited: Android can start scheduled scans late.'}
            </small>
          </div>
          {state.exactAlarms ? (
            <Badge tone="success" dot>Allowed</Badge>
          ) : (
            <button type="button" className="btn btn-secondary btn-sm" onClick={allowExactAlarms} aria-label="Allow Alarms & reminders">
              Allow
            </button>
          )}
        </div>
      </div>
      {state.enabled && !state.notifications && (
        <div className="info-strip subtle">
          <TriangleAlert size={15} />
          <span>Notifications are off for Lantern, so Android hides the background notice.</span>
          <button type="button" className="btn btn-secondary btn-sm" onClick={() => bridge.openNotificationSettings()}>
            Notification settings
          </button>
        </div>
      )}
      {state.enabled && !state.batteryExempt && (
        <div className="info-strip subtle">
          <TriangleAlert size={15} />
          <span>Background running is on, but battery optimisation can still pause scans and scheduled checks when the screen is off.</span>
        </div>
      )}
      {state.enabled && !state.exactAlarms && (
        <div className="info-strip subtle">
          <TriangleAlert size={15} />
          <span>Background running is on, but Alarms &amp; reminders is off. Android can start scheduled scans late; tap Allow next to Alarms &amp; reminders to get exact wake-ups.</span>
        </div>
      )}
    </section>
  );
}

// ===========================================================================
// General
// ===========================================================================

function GeneralTab() {
  const { api, navigate, toast, refreshBootstrap } = useApp();
  const [general, setGeneral] = useState<GeneralSettings | null>(null);
  const [profiles, setProfiles] = useState<ScanProfile[]>([]);
  const [name, setName] = useState('');
  const [profileId, setProfileId] = useState('');
  const [scanDays, setScanDays] = useState('0');
  const [eventDays, setEventDays] = useState('0');
  const [speedDays, setSpeedDays] = useState('0');
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [exporting, setExporting] = useState(false);
  const [importing, setImporting] = useState(false);
  const fileRef = useRef<HTMLInputElement | null>(null);
  const loaded = useRef(false);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const [g, p] = await Promise.all([api<GeneralSettings>('/settings/general'), api<ScanProfile[]>('/profiles')]);
      setGeneral(g);
      setProfiles(p);
      setName(g.network_name);
      setProfileId(g.default_profile);
      setScanDays(String(g.scan_retention_days ?? 0));
      setEventDays(String(g.event_retention_days ?? 0));
      setSpeedDays(String(g.speedtest_retention_days ?? 0));
      setError(null);
      loaded.current = true;
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setLoading(false);
    }
  }, [api]);

  useEffect(() => {
    void load();
  }, [load]);

  const retentionValue = (value: string) => {
    const n = Number(value);
    return Number.isFinite(n) ? Math.max(0, Math.min(3650, Math.round(n))) : 0;
  };

  const dirty =
    !!general &&
    (name.trim() !== general.network_name ||
      profileId !== general.default_profile ||
      retentionValue(scanDays) !== (general.scan_retention_days ?? 0) ||
      retentionValue(eventDays) !== (general.event_retention_days ?? 0) ||
      retentionValue(speedDays) !== (general.speedtest_retention_days ?? 0));

  const save = async (e: FormEvent) => {
    e.preventDefault();
    if (!name.trim()) {
      toast('Network name cannot be empty', 'error');
      return;
    }
    setSaving(true);
    try {
      const g = await api<GeneralSettings>('/settings/general', {
        method: 'PATCH',
        json: {
          network_name: name.trim(),
          default_profile: profileId,
          scan_retention_days: retentionValue(scanDays),
          event_retention_days: retentionValue(eventDays),
          speedtest_retention_days: retentionValue(speedDays),
        },
      });
      setGeneral(g);
      setName(g.network_name);
      setProfileId(g.default_profile);
      setScanDays(String(g.scan_retention_days ?? 0));
      setEventDays(String(g.event_retention_days ?? 0));
      setSpeedDays(String(g.speedtest_retention_days ?? 0));
      toast('Settings saved', 'success');
    } catch (err) {
      toast(errorMessage(err), 'error');
    } finally {
      setSaving(false);
    }
  };

  const exportData = async () => {
    setExporting(true);
    try {
      const data = await api<unknown>('/export');
      const stamp = new Date().toISOString().slice(0, 19).replace(/[:T]/g, '-');
      downloadBlob(new Blob([JSON.stringify(data, null, 2)], { type: 'application/json' }), `lantern-export-${stamp}.json`);
      toast('Export downloaded', 'success');
    } catch (err) {
      toast(errorMessage(err), 'error');
    } finally {
      setExporting(false);
    }
  };

  const importFile = async (file: File) => {
    setImporting(true);
    try {
      let payload: unknown;
      try {
        payload = JSON.parse(await file.text());
      } catch {
        throw new Error('That file is not valid JSON.');
      }
      const res = await api<ImportResult>('/import', { method: 'POST', json: payload });
      const total = Object.values(res.imported || {}).reduce((a, b) => a + b, 0);
      const skipped = Object.values(res.skipped || {}).reduce((a, b) => a + b, 0);
      toast(
        `Backup imported: ${total} item${total === 1 ? '' : 's'} added or updated${skipped ? `, ${skipped} skipped` : ''}`,
        'success',
      );
      await refreshBootstrap();
      await load();
    } catch (err) {
      toast(errorMessage(err), 'error');
    } finally {
      setImporting(false);
      if (fileRef.current) fileRef.current.value = '';
    }
  };

  if (loading && !general) {
    return <LoadingBlock label="Loading settings…" />;
  }
  if (error && !general) {
    return <ErrorBox message={error} onRetry={() => void load()} />;
  }

  return (
    <div className="settings-stack">
      <AndroidBackgroundCard />
      <section className="card settings-card">
        <div className="settings-card-head">
          <span className="settings-card-icon"><Settings2 size={18} /></span>
          <div>
            <h2>Network &amp; scanning</h2>
            <p>Names and defaults used across the app.</p>
          </div>
        </div>
        <form onSubmit={save} className="form-grid">
          <Field label="Network name" htmlFor="gen-name" hint="Shown on the dashboard and in alerts. Up to 48 characters.">
            <input id="gen-name" className="input" value={name} maxLength={48} onChange={(e) => setName(e.target.value)} placeholder="My Network" />
          </Field>
          <Field label="Default scan profile" htmlFor="gen-profile" hint="Used when you press “Run scan” without choosing a profile, and by schedules without an explicit choice.">
            <select id="gen-profile" className="select" value={profileId} onChange={(e) => setProfileId(e.target.value)}>
              {profiles.map((p) => (
                <option key={p.id} value={p.id}>
                  {p.name} {p.builtin ? '' : '(custom)'}
                </option>
              ))}
            </select>
          </Field>
          <Field label="Keep scan history (days)" htmlFor="gen-ret-scan" hint="Scans older than this are removed. 0 keeps them forever.">
            <input id="gen-ret-scan" type="number" className="input" min={0} max={3650} value={scanDays} onChange={(e) => setScanDays(e.target.value)} />
          </Field>
          <Field label="Keep activity history (days)" htmlFor="gen-ret-events" hint="Removes old events, webhook delivery history and device uptime samples. 0 keeps them forever.">
            <input id="gen-ret-events" type="number" className="input" min={0} max={3650} value={eventDays} onChange={(e) => setEventDays(e.target.value)} />
          </Field>
          <Field label="Keep speed tests (days)" htmlFor="gen-ret-speed" hint="Speed tests older than this are removed. 0 keeps them forever.">
            <input id="gen-ret-speed" type="number" className="input" min={0} max={3650} value={speedDays} onChange={(e) => setSpeedDays(e.target.value)} />
          </Field>
          <div className="span-2 form-actions">
            <button type="button" className="btn btn-secondary" onClick={() => navigate('scans', 'profiles')}>
              <SlidersHorizontal size={15} /> Manage scan profiles
            </button>
            <button type="submit" className="btn btn-primary" disabled={!dirty || saving}>
              {saving ? <Spinner size={15} /> : <Save size={15} />} Save changes
            </button>
          </div>
        </form>
      </section>

      <section className="card settings-card">
        <div className="settings-card-head">
          <span className="settings-card-icon"><Database size={18} /></span>
          <div>
            <h2>Your data</h2>
            <p>Everything is stored locally in the agent’s SQLite database.</p>
          </div>
        </div>
        <div className="export-row">
          <div>
            <strong>Export or import a backup</strong>
            <p className="section-hint">Export downloads a JSON file with devices, custom profiles, scan history, events, speed tests, schedules, webhooks and settings. Import adds or updates those items from a backup; existing items that are not in the file are kept.</p>
          </div>
          <div className="export-actions">
            <button type="button" className="btn btn-secondary" onClick={() => void exportData()} disabled={exporting || importing}>
              {exporting ? <Spinner size={15} /> : <Download size={15} />} Export JSON
            </button>
            <button type="button" className="btn btn-secondary" onClick={() => fileRef.current?.click()} disabled={importing || exporting}>
              {importing ? <Spinner size={15} /> : <Upload size={15} />} Import JSON
            </button>
            <input
              ref={fileRef}
              type="file"
              accept="application/json,.json"
              hidden
              onChange={(e) => {
                const file = e.target.files?.[0];
                if (file) void importFile(file);
              }}
            />
          </div>
        </div>
        <div className="info-strip subtle">
          <FileJson size={15} />
          <span>Format: <span className="mono">lantern-export-v1</span>. API tokens, passwords and the relay enrollment token are never included in exports. Webhook signing secrets are included, so keep backup files private.</span>
        </div>
      </section>
    </div>
  );
}

// ===========================================================================
// Security
// ===========================================================================

function SecurityTab() {
  const { api, bootstrap, cloud, toast, refreshBootstrap } = useApp();
  const [current, setCurrent] = useState('');
  const [next, setNext] = useState('');
  const [confirm, setConfirm] = useState('');
  const [pwBusy, setPwBusy] = useState(false);
  const [pwError, setPwError] = useState<string | null>(null);

  const [tokens, setTokens] = useState<ApiTokenInfo[]>([]);
  const [tokensLoading, setTokensLoading] = useState(true);
  const [tokensError, setTokensError] = useState<string | null>(null);
  const [tokenName, setTokenName] = useState('');
  const [tokenScope, setTokenScope] = useState<'full' | 'read'>('full');
  const [tokenExpiry, setTokenExpiry] = useState('never');
  const [tokenBusy, setTokenBusy] = useState(false);
  const [newToken, setNewToken] = useState<string | null>(null);
  const [deleteToken, setDeleteToken] = useState<ApiTokenInfo | null>(null);
  const [deleting, setDeleting] = useState(false);
  const [sessions, setSessions] = useState<ApiSessionInfo[]>([]);
  const [sessionsError, setSessionsError] = useState<string | null>(null);
  const [revokingSession, setRevokingSession] = useState<string | null>(null);

  const localAuth = bootstrap.auth_enabled && !bootstrap.auth_disabled && !cloud;

  const loadTokens = useCallback(async () => {
    if (!localAuth) {
      setTokensLoading(false);
      return;
    }
    try {
      const list = await api<ApiTokenInfo[]>('/auth/tokens');
      setTokens(list);
      setTokensError(null);
    } catch (err) {
      setTokensError(errorMessage(err));
    } finally {
      setTokensLoading(false);
    }
  }, [api, localAuth]);

  const loadSessions = useCallback(async () => {
    if (!localAuth) return;
    try {
      const list = await api<ApiSessionInfo[]>('/auth/sessions');
      setSessions(list);
      setSessionsError(null);
    } catch (err) {
      setSessionsError(errorMessage(err));
    }
  }, [api, localAuth]);

  useEffect(() => {
    void loadTokens();
    void loadSessions();
  }, [loadTokens, loadSessions]);

  const revokeSession = async (id: string) => {
    setRevokingSession(id);
    try {
      await api(`/auth/sessions/${encodeURIComponent(id)}`, { method: 'DELETE' });
      toast('Session revoked', 'success');
      await loadSessions();
    } catch (err) {
      toast(errorMessage(err), 'error');
    } finally {
      setRevokingSession(null);
    }
  };

  const changePassword = async (e: FormEvent) => {
    e.preventDefault();
    setPwError(null);
    if (!current || !next) {
      setPwError('Fill in your current password and a new password.');
      return;
    }
    if (next.length < 8) {
      setPwError('The new password needs at least 8 characters.');
      return;
    }
    if (next !== confirm) {
      setPwError('The new passwords do not match.');
      return;
    }
    setPwBusy(true);
    try {
      const res = await api<{ ok: boolean; message?: string }>('/auth/password', {
        method: 'POST',
        json: { current_password: current, new_password: next },
      });
      toast(res.message || 'Password updated', 'success');
      setCurrent('');
      setNext('');
      setConfirm('');
    } catch (err) {
      setPwError(errorMessage(err));
    } finally {
      setPwBusy(false);
    }
  };

  const createToken = async (e: FormEvent) => {
    e.preventDefault();
    if (!tokenName.trim()) {
      toast('Give the token a name so you remember where it is used', 'error');
      return;
    }
    setTokenBusy(true);
    try {
      const res = await api<{ token: string; info: ApiTokenInfo }>('/auth/tokens', {
        method: 'POST',
        json: {
          name: tokenName.trim(),
          scope: tokenScope,
          expires_in_days: tokenExpiry === 'never' ? null : Number(tokenExpiry),
        },
      });
      setNewToken(res.token);
      setTokenName('');
      await loadTokens();
    } catch (err) {
      toast(errorMessage(err), 'error');
    } finally {
      setTokenBusy(false);
    }
  };

  const confirmDeleteToken = async () => {
    if (!deleteToken) return;
    setDeleting(true);
    try {
      await api(`/auth/tokens/${encodeURIComponent(deleteToken.id)}`, { method: 'DELETE' });
      toast('API token revoked', 'success');
      setDeleteToken(null);
      await loadTokens();
    } catch (err) {
      toast(errorMessage(err), 'error');
    } finally {
      setDeleting(false);
    }
  };

  const logout = async () => {
    try {
      await fetch('/api/auth/logout', { method: 'POST', credentials: 'same-origin' });
    } catch {
      // ignore
    }
    window.location.hash = '';
    await refreshBootstrap();
  };

  if (cloud) {
    return (
      <div className="card settings-card">
        <div className="settings-card-head">
          <span className="settings-card-icon"><ShieldCheck size={18} /></span>
          <div>
            <h2>Managed by the relay</h2>
            <p>You are viewing this agent through the cloud relay. Sign-in and API tokens belong to your relay account, so agent password settings are not changed from here.</p>
          </div>
        </div>
        <button type="button" className="btn btn-secondary" onClick={() => cloud.onBack()}>
          <Cloud size={15} /> Back to the fleet
        </button>
      </div>
    );
  }

  return (
    <div className="settings-stack">
      {!localAuth && (
        <div className="card settings-card">
          <div className="settings-card-head">
            <span className="settings-card-icon"><TriangleAlert size={18} /></span>
            <div>
              <h2>Authentication is disabled</h2>
              <p>This agent was started with <span className="mono">--no-auth</span>. Anyone who can reach it has full access. Do not expose it to untrusted networks. Restart without that flag to create and use an admin account.</p>
            </div>
          </div>
        </div>
      )}

      {localAuth && (
        <section className="card settings-card">
          <div className="settings-card-head">
            <span className="settings-card-icon"><Lock size={18} /></span>
            <div>
              <h2>Admin password</h2>
              <p>Signed in as <strong>{bootstrap.user?.username}</strong>. Changing the password signs out your other sessions.</p>
            </div>
          </div>
          <form onSubmit={changePassword} className="form-grid">
            {pwError && <div className="form-error span-2">{pwError}</div>}
            <Field label="Current password" htmlFor="pw-current" className="span-2">
              <input id="pw-current" type="password" className="input" autoComplete="current-password" value={current} onChange={(e) => setCurrent(e.target.value)} />
            </Field>
            <Field label="New password" htmlFor="pw-new" hint="At least 8 characters.">
              <input id="pw-new" type="password" className="input" autoComplete="new-password" value={next} onChange={(e) => setNext(e.target.value)} />
            </Field>
            <Field label="Confirm new password" htmlFor="pw-confirm">
              <input id="pw-confirm" type="password" className="input" autoComplete="new-password" value={confirm} onChange={(e) => setConfirm(e.target.value)} />
            </Field>
            <div className="span-2 form-actions">
              <button type="submit" className="btn btn-primary" disabled={pwBusy || !current || !next}>
                {pwBusy ? <Spinner size={15} /> : <KeyRound size={15} />} Update password
              </button>
            </div>
          </form>
        </section>
      )}

      {localAuth && (
        <section className="card settings-card">
          <div className="settings-card-head">
            <span className="settings-card-icon"><KeyRound size={18} /></span>
            <div>
              <h2>API tokens</h2>
              <p>For scripts and integrations. Send a token as <span className="mono">Authorization: Bearer lt_…</span>. Choose full access or read-only, and an optional expiry. Keep tokens secret.</p>
            </div>
          </div>

          {newToken && (
            <div className="token-reveal">
              <div className="token-reveal-head">
                <strong><Check size={15} /> Token created — copy it now</strong>
                <button type="button" className="icon-btn" onClick={() => setNewToken(null)} aria-label="Dismiss new token">
                  <X size={16} />
                </button>
              </div>
              <p>This is the only time the full token is shown. Store it somewhere safe.</p>
              <div className="token-code">
                <code className="mono">{newToken}</code>
                <CopyButton text={newToken} label="Copy token" />
              </div>
            </div>
          )}

          <form onSubmit={createToken} className="token-create">
            <input
              className="input"
              placeholder="Token name, e.g. home-assistant or backup script"
              value={tokenName}
              maxLength={64}
              onChange={(e) => setTokenName(e.target.value)}
              aria-label="New token name"
            />
            <select className="select" value={tokenScope} onChange={(e) => setTokenScope(e.target.value as 'full' | 'read')} aria-label="Token scope">
              <option value="full">Full access</option>
              <option value="read">Read-only (GET requests)</option>
            </select>
            <select className="select" value={tokenExpiry} onChange={(e) => setTokenExpiry(e.target.value)} aria-label="Token expiry">
              <option value="never">Never expires</option>
              <option value="7">Expires in 7 days</option>
              <option value="30">Expires in 30 days</option>
              <option value="90">Expires in 90 days</option>
            </select>
            <button type="submit" className="btn btn-primary" disabled={tokenBusy || !tokenName.trim()}>
              {tokenBusy ? <Spinner size={15} /> : <Plus size={15} />} Create token
            </button>
          </form>

          {tokensLoading ? (
            <LoadingBlock label="Loading tokens…" />
          ) : tokensError ? (
            <ErrorBox message={tokensError} onRetry={() => void loadTokens()} />
          ) : tokens.length === 0 ? (
            <p className="section-hint">No API tokens yet.</p>
          ) : (
            <div className="table-wrap">
              <table className="data-table compact">
                <thead>
                  <tr>
                    <th>Name</th>
                    <th>Prefix</th>
                    <th>Scope</th>
                    <th>Expires</th>
                    <th>Created</th>
                    <th>Last used</th>
                    <th aria-label="Actions" />
                  </tr>
                </thead>
                <tbody>
                  {tokens.map((t) => (
                    <tr key={t.id}>
                      <td><strong>{t.name}</strong></td>
                      <td className="mono">{t.prefix}…</td>
                      <td><Badge tone={t.scope === 'read' ? 'info' : 'neutral'}>{t.scope === 'read' ? 'Read-only' : 'Full access'}</Badge></td>
                      <td>{t.expires_at ? formatDateTime(t.expires_at) : 'Never'}</td>
                      <td>{formatRelative(t.created_at)}</td>
                      <td>{t.last_used_at ? formatRelative(t.last_used_at) : 'Never'}</td>
                      <td>
                        <button type="button" className="icon-btn danger-hover" title="Revoke token" aria-label={`Revoke token ${t.name}`} onClick={() => setDeleteToken(t)}>
                          <Trash2 size={15} />
                        </button>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}

          <div className="session-row">
            <div>
              <strong>Active sessions</strong>
              <small>Browsers signed in to this account. Revoke any you do not recognise.</small>
            </div>
            <button type="button" className="btn btn-secondary btn-sm" onClick={() => void logout()}>
              Log out this browser
            </button>
          </div>
          {sessionsError ? (
            <p className="section-hint">{sessionsError}</p>
          ) : sessions.length > 0 ? (
            <div className="table-wrap">
              <table className="data-table compact">
                <thead>
                  <tr>
                    <th>Started</th>
                    <th>Expires</th>
                    <th>Status</th>
                    <th aria-label="Actions" />
                  </tr>
                </thead>
                <tbody>
                  {sessions.map((s) => (
                    <tr key={s.id}>
                      <td>{formatDateTime(s.created_at)}</td>
                      <td>{formatDateTime(s.expires_at)}</td>
                      <td>{s.current ? <Badge tone="success">This browser</Badge> : <Badge tone="neutral">Signed in</Badge>}</td>
                      <td>
                        {!s.current && (
                          <button type="button" className="btn btn-danger-soft btn-xs" onClick={() => void revokeSession(s.id)} disabled={revokingSession === s.id}>
                            {revokingSession === s.id ? <Spinner size={12} /> : null} Revoke
                          </button>
                        )}
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          ) : null}
        </section>
      )}

      <ConfirmDialog
        open={!!deleteToken}
        title={`Revoke token “${deleteToken?.name || ''}”?`}
        message="Any script using this token will stop working immediately. This cannot be undone."
        confirmLabel="Revoke token"
        danger
        busy={deleting}
        onConfirm={() => void confirmDeleteToken()}
        onClose={() => setDeleteToken(null)}
      />
    </div>
  );
}

// ===========================================================================
// Relay
// ===========================================================================

const AGENT_STEPS = [
  {
    title: 'Run a relay',
    text: 'Host Lantern in relay mode on any server with a public address, or use the Docker image.',
    code: 'lantern relay --bind 0.0.0.0 --port 8080 --public-url https://relay.example.com',
  },
  {
    title: 'Open the relay portal',
    text: 'Sign in at your relay URL, choose “Enroll agent”, and give it a name.',
    code: null as string | null,
  },
  {
    title: 'Connect the agent',
    text: 'Paste the relay URL and the one-time token here, or run the enroll command on the agent host.',
    code: 'lantern enroll --relay wss://relay.example.com --token lr_… --name "Home"',
  },
];

function RelayTab() {
  const { api, features, toast, navigate } = useApp();
  const [status, setStatus] = useState<RelayStatus | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [enabled, setEnabled] = useState(false);
  const [relayUrl, setRelayUrl] = useState('');
  const [token, setToken] = useState('');
  const [agentName, setAgentName] = useState('');
  const [saving, setSaving] = useState(false);
  const [disconnecting, setDisconnecting] = useState(false);
  const [formError, setFormError] = useState<string | null>(null);
  const [copiedId, setCopiedId] = useState(false);

  const applyStatus = useCallback((s: RelayStatus) => {
    setStatus(s);
    setEnabled(s.enabled);
    setRelayUrl(s.relay_url || '');
    setAgentName(s.agent_name || '');
  }, []);

  const loadStatus = useCallback(async () => {
    try {
      const s = await api<RelayStatus>('/settings/relay');
      applyStatus(s);
      setError(null);
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setLoading(false);
    }
  }, [api, applyStatus]);

  useEffect(() => {
    void loadStatus();
  }, [loadStatus]);

  useLiveRefresh(() => void loadStatus());

  // Poll briefly while a saved configuration is still dialling the relay.
  useEffect(() => {
    if (!status || !status.enabled || status.connected || status.last_error) return;
    let n = 0;
    const t = window.setInterval(async () => {
      n += 1;
      if (n > 12) {
        window.clearInterval(t);
        return;
      }
      try {
        const s = await api<RelayStatus>('/settings/relay');
        setStatus(s);
        if (s.connected || s.last_error || !s.enabled) window.clearInterval(t);
      } catch {
        // Keep trying until the attempt budget runs out.
      }
    }, 1500);
    return () => window.clearInterval(t);
  }, [status, api]);

  const save = async (e: FormEvent) => {
    e.preventDefault();
    setFormError(null);
    if (enabled && !relayUrl.trim()) {
      setFormError('Enter the relay URL, for example https://relay.example.com.');
      return;
    }
    if (enabled && !status?.has_token && !token.trim()) {
      setFormError('Paste the enrollment token from the relay portal. It starts with lr_.');
      return;
    }
    setSaving(true);
    try {
      const s = await api<RelayStatus>('/settings/relay', {
        method: 'PUT',
        json: {
          enabled,
          relay_url: relayUrl.trim(),
          token: token.trim() || null,
          agent_name: agentName.trim() || null,
        },
      });
      applyStatus(s);
      setToken('');
      toast(enabled ? 'Relay settings saved — connecting…' : 'Relay settings saved', 'success');
    } catch (err) {
      const msg = errorMessage(err);
      setFormError(msg);
      toast(msg, 'error');
    } finally {
      setSaving(false);
    }
  };

  const disconnect = async () => {
    setDisconnecting(true);
    setFormError(null);
    try {
      const s = await api<RelayStatus>('/settings/relay', {
        method: 'PUT',
        json: { enabled: false, relay_url: relayUrl.trim(), agent_name: agentName.trim() || null },
      });
      applyStatus(s);
      toast('Relay disconnected', 'success');
    } catch (err) {
      toast(errorMessage(err), 'error');
    } finally {
      setDisconnecting(false);
    }
  };

  const copyAgentId = async () => {
    if (!status?.agent_id) return;
    try {
      await navigator.clipboard.writeText(status.agent_id);
      setCopiedId(true);
      window.setTimeout(() => setCopiedId(false), 1500);
    } catch {
      toast('Could not copy', 'error');
    }
  };

  if (loading && !status) return <LoadingBlock label="Checking relay status…" />;
  if (error && !status) return <ErrorBox message={error} onRetry={() => void loadStatus()} />;
  if (!status) return null;

  const stateKey = status.connected ? 'connected' : status.enabled ? (status.last_error ? 'error' : 'connecting') : status.configured ? 'off' : 'new';
  const stateTitle =
    stateKey === 'connected'
      ? 'Connected through the cloud relay'
      : stateKey === 'error'
        ? 'Could not connect to the relay'
        : stateKey === 'connecting'
          ? 'Connecting to the relay…'
          : stateKey === 'off'
            ? 'Relay is configured but turned off'
            : 'Not connected to a relay';
  const stateText =
    stateKey === 'connected'
      ? 'This agent holds an outbound encrypted tunnel to your relay. Open the relay portal to reach it from anywhere — no port forwarding needed.'
      : stateKey === 'error'
        ? 'The agent will keep retrying in the background. Check the URL, the token, and that the relay is online.'
        : stateKey === 'connecting'
          ? 'Dialling the relay and authenticating with the saved token.'
          : stateKey === 'off'
            ? 'Turn the relay on and save to connect.'
            : 'Add a relay URL and enrollment token to reach this agent from anywhere.';

  return (
    <div className="settings-stack">
      <section className={`card relay-status-card is-${stateKey}`}>
        <div className="relay-status-head">
          <span className="relay-status-icon">
            <Cloud size={22} />
            <span className={`relay-status-dot dot-${stateKey}`} />
          </span>
          <div className="relay-status-text">
            <h2>{stateTitle}</h2>
            <p>{stateText}</p>
          </div>
          {stateKey === 'connecting' && <Spinner size={20} />}
          {stateKey === 'connected' && <Badge tone="success" dot>Online</Badge>}
        </div>
        {status.configured && (
          <dl className="info-grid relay-facts">
            <div>
              <dt>Relay URL</dt>
              <dd className="mono">{status.relay_url || '—'}</dd>
            </div>
            <div>
              <dt>Agent ID</dt>
              <dd className="mono">
                {status.agent_id || 'Assigned on first connect'}
                {status.agent_id && (
                  <button type="button" className="copy-btn" onClick={() => void copyAgentId()} title="Copy agent ID" aria-label="Copy agent ID">
                    {copiedId ? <Check size={14} /> : <Copy size={14} />}
                  </button>
                )}
              </dd>
            </div>
            <div>
              <dt>Agent name</dt>
              <dd>{status.agent_name || '—'}</dd>
            </div>
            <div>
              <dt>Last connected</dt>
              <dd>{status.last_connected_at ? formatRelative(status.last_connected_at) : 'Never'}</dd>
            </div>
            {status.last_error && (
              <div className="span-2">
                <dt>Last error</dt>
                <dd className="text-danger">{status.last_error}</dd>
              </div>
            )}
          </dl>
        )}
      </section>

      {!features.cloud_relay && (
        <div className="inline-warning">
          <TriangleAlert size={17} />
          <div>
            <strong>The “Cloud relay” feature flag is off.</strong>
            <span>Turn it on to connect through a relay. You can still disconnect or edit saved details below.</span>
          </div>
          <button type="button" className="btn btn-secondary btn-sm" onClick={() => navigate('settings', 'features')}>
            Open feature flags
          </button>
        </div>
      )}

      <div className="relay-grid">
        <section className="card settings-card">
          <div className="settings-card-head">
            <span className="settings-card-icon"><Cloud size={18} /></span>
            <div>
              <h2>Relay connection</h2>
              <p>The agent dials out to the relay, so it works behind NAT and firewalls.</p>
            </div>
          </div>
          <form onSubmit={save} className="form-grid">
            {formError && <div className="form-error span-2">{formError}</div>}
            <div className="span-2 toggle-inline toggle-box">
              <Toggle checked={enabled} onChange={setEnabled} label="Connect through a cloud relay" disabled={!features.cloud_relay && !status.enabled} />
              <div>
                <strong>Connect through a cloud relay</strong>
                <small>Uses an outbound WebSocket (ws:// or wss://) with TLS on port 443 for secure relays.</small>
              </div>
            </div>
            <Field label="Relay URL" htmlFor="relay-url" className="span-2" hint="Accepts https://, wss://, http:// or ws://. For example https://relay.example.com.">
              <input
                id="relay-url"
                className="input mono"
                value={relayUrl}
                onChange={(e) => setRelayUrl(e.target.value)}
                placeholder="https://relay.example.com"
                spellCheck={false}
                autoComplete="off"
              />
            </Field>
            <Field
              label="Enrollment token"
              htmlFor="relay-token"
              className="span-2"
              hint={status.has_token ? 'A token is stored on this agent. Leave blank to keep it; paste a new one to replace it.' : 'Shown once when you create an agent in the relay portal. It starts with lr_.'}
            >
              <input
                id="relay-token"
                className="input mono"
                type="password"
                value={token}
                onChange={(e) => setToken(e.target.value)}
                placeholder={status.has_token ? '•••••••• (saved — leave blank to keep)' : 'lr_…'}
                autoComplete="off"
                spellCheck={false}
              />
            </Field>
            <Field label="Agent name" htmlFor="relay-name" className="span-2" hint="How this machine is labelled in the relay fleet.">
              <input id="relay-name" className="input" value={agentName} maxLength={64} onChange={(e) => setAgentName(e.target.value)} placeholder="e.g. Home Lab" />
            </Field>
            <div className="span-2 form-actions">
              {status.enabled && (
                <button type="button" className="btn btn-danger-soft" onClick={() => void disconnect()} disabled={disconnecting || saving}>
                  {disconnecting ? <Spinner size={15} /> : <X size={15} />} Disconnect relay
                </button>
              )}
              <button type="submit" className="btn btn-primary" disabled={saving || disconnecting}>
                {saving ? <Spinner size={15} /> : <Save size={15} />} {enabled ? 'Save & connect' : 'Save'}
              </button>
            </div>
          </form>
        </section>

        <section className="card settings-card relay-guide">
          <div className="settings-card-head">
            <span className="settings-card-icon"><Info size={18} /></span>
            <div>
              <h2>How the relay works</h2>
              <p>Three steps, no inbound firewall rules.</p>
            </div>
          </div>
          <ol className="relay-steps">
            {AGENT_STEPS.map((s, i) => (
              <li key={s.title}>
                <span className="relay-step-num">{i + 1}</span>
                <div>
                  <strong>{s.title}</strong>
                  <p>{s.text}</p>
                  {s.code && (
                    <div className="code-block">
                      <code className="mono">{s.code}</code>
                      <CopyButton text={s.code} />
                    </div>
                  )}
                </div>
              </li>
            ))}
          </ol>
          <div className="nat-tip">
            <ShieldCheck size={15} />
            <span>The tunnel is outbound-only. Once connected, the relay portal lets you open this agent’s full dashboard through the encrypted tunnel. You can also paste the URL and token into any agent’s Settings → Relay.</span>
          </div>
        </section>
      </div>
    </div>
  );
}

// ===========================================================================
// About
// ===========================================================================

const CLI_COMMANDS: { cmd: string; text: string }[] = [
  { cmd: 'lantern serve', text: 'Run the agent and web UI (default on 127.0.0.1:9000).' },
  { cmd: 'lantern relay', text: 'Run the cloud relay control plane.' },
  { cmd: 'lantern scan', text: 'Scan the local network from the terminal.' },
  { cmd: 'lantern network', text: 'Show interfaces, gateway, DNS, public IP and NAT type.' },
  { cmd: 'lantern stun', text: 'Test STUN servers and describe your NAT.' },
  { cmd: 'lantern ping | traceroute | dns | ports | whois', text: 'Run diagnostics without the web UI.' },
  { cmd: 'lantern speedtest', text: 'Measure download, upload and latency.' },
  { cmd: 'lantern enroll --relay … --token … --name …', text: 'Save relay settings before starting the agent.' },
  { cmd: 'lantern reset-password', text: 'Reset the admin password from the machine itself.' },
];

function AboutTab() {
  const { api, bootstrap, cloud } = useApp();
  const [meta, setMeta] = useState<SystemMeta | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const m = await api<SystemMeta>('/system/meta');
      setMeta(m);
      setError(null);
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setLoading(false);
    }
  }, [api]);

  useEffect(() => {
    void load();
  }, [load]);

  if (loading && !meta) return <LoadingBlock label="Reading system information…" />;
  if (error && !meta) return <ErrorBox message={error} onRetry={() => void load()} />;
  if (!meta) return null;

  const flags = Object.entries(meta.features);
  const enabledFlags = flags.filter(([, v]) => v).length;

  return (
    <div className="settings-stack">
      <section className="card about-hero">
        <div className="about-brand">
          <BrandMark size={52} />
          <div>
            <div className="about-title-row">
              <h2>Lantern</h2>
              <Badge tone="accent">v{meta.version}</Badge>
            </div>
            <p>
              A friendly network scanner, monitor and diagnostics kit. Self-hosted on your own hardware, or reachable from anywhere through a Lantern relay. Written in Rust, with an embedded web UI that runs on Linux, Windows and Android.
            </p>
          </div>
        </div>
        <div className="about-highlights">
          <div><strong>Discover</strong><span>ICMP, ARP, mDNS, SSDP, NetBIOS, reverse DNS, banners, web fingerprints, OUI vendors.</span></div>
          <div><strong>Understand</strong><span>Device identity, open ports, services, history, alerts, topology and network pulse.</span></div>
          <div><strong>Diagnose</strong><span>Ping, traceroute, DNS, port scan, WHOIS, Wake-on-LAN, STUN/NAT, speed test.</span></div>
          <div><strong>Reach it</strong><span>Self-hosted, reverse proxy, UPnP/NAT-PMP, or outbound cloud relay with no open ports.</span></div>
        </div>
      </section>

      <div className="about-grid">
        <section className="card settings-card">
          <div className="settings-card-head">
            <span className="settings-card-icon"><Info size={18} /></span>
            <div>
              <h2>Agent details</h2>
              <p>{cloud ? `Live information from ${cloud.agentName} through the relay tunnel.` : 'Live information from this running instance.'}</p>
            </div>
          </div>
          <dl className="info-grid">
            <div><dt>Version</dt><dd className="mono">{meta.version}</dd></div>
            <div><dt>Mode</dt><dd>{cloud ? 'agent (via relay)' : meta.mode}</dd></div>
            <div><dt>Operating system</dt><dd>{meta.os_label} <span className="muted">({meta.os})</span></dd></div>
            <div><dt>Architecture</dt><dd className="mono">{meta.arch}</dd></div>
            <div><dt>Hostname</dt><dd>{meta.hostname}</dd></div>
            <div><dt>Uptime</dt><dd>{formatUptime(meta.uptime_secs)}</dd></div>
            <div><dt>Vendor database</dt><dd>{meta.oui_vendors.toLocaleString()} OUI entries</dd></div>
            <div><dt>Feature flags</dt><dd>{enabledFlags} of {flags.length} enabled</dd></div>
            <div><dt>Authentication</dt><dd>{meta.auth_enabled ? 'Admin account enabled' : 'Disabled (--no-auth)'}</dd></div>
            <div><dt>Reverse proxy trust</dt><dd>{meta.trust_proxy ? 'Enabled (--trust-proxy)' : 'Off — direct connections'}</dd></div>
            <div><dt>Public URL</dt><dd className="mono">{meta.public_url || 'Not set'}</dd></div>
            <div><dt>Data directory</dt><dd className="mono small-mono">{meta.data_dir}</dd></div>
          </dl>
        </section>

        <section className="card settings-card">
          <div className="settings-card-head">
            <span className="settings-card-icon"><Cloud size={18} /></span>
            <div>
              <h2>Remote access</h2>
              <p>Ways to reach this agent from outside your network.</p>
            </div>
          </div>
          <ul className="about-list">
            <li>
              <strong>Direct / self-hosted</strong>
              <span>Run with <span className="mono">--bind 0.0.0.0</span> and open the port on your LAN or VPN. Best on a trusted network.</span>
            </li>
            <li>
              <strong>Reverse proxy with TLS</strong>
              <span>Put Caddy, nginx or Traefik in front and start Lantern with <span className="mono">--trust-proxy</span> so <span className="mono">X-Forwarded-*</span> headers are honoured. WebSockets are required for live updates.</span>
            </li>
            <li>
              <strong>Cloud relay</strong>
              <span>Agents connect outbound to a relay you host. Open the relay portal, create a token, and paste it into Settings → Relay. No port forwarding, no inbound firewall rules.</span>
            </li>
            <li>
              <strong>STUN &amp; router port mapping</strong>
              <span>Check NAT behaviour on the Network → STUN &amp; NAT tab. UPnP / NAT-PMP can open a temporary port on supported routers.</span>
            </li>
          </ul>
          <div className="about-actions">
            <a className="btn btn-secondary btn-sm" href="/metrics" target="_blank" rel="noreferrer noopener">
              <ExternalLink size={14} /> Prometheus /metrics
            </a>
            <span className="section-hint">Available when the Prometheus flag is on{cloud ? ' (reachable directly on the agent)' : ''}.</span>
          </div>
        </section>
      </div>

      <section className="card settings-card">
        <div className="settings-card-head">
          <span className="settings-card-icon"><Code2 size={18} /></span>
          <div>
            <h2>Command line companion</h2>
            <p>The same binary runs the agent, the relay and all diagnostics.</p>
          </div>
        </div>
        <div className="cli-list">
          {CLI_COMMANDS.map((c) => (
            <div key={c.cmd} className="cli-row">
              <code className="mono">{c.cmd}</code>
              <span>{c.text}</span>
            </div>
          ))}
        </div>
        <p className="section-hint">Agent {bootstrap.version}{bootstrap.user ? ` · signed in as ${bootstrap.user.username}` : ''}</p>
      </section>
    </div>
  );
}

// ===========================================================================
// Page
// ===========================================================================

export function SettingsPage() {
  const { route, navigate, cloud, features } = useApp();
  const valid: SettingsTab[] = ['appearance', 'features', 'general', 'security', 'relay', 'about'];
  let tab: SettingsTab = (valid as string[]).includes(route.sub || '') ? (route.sub as SettingsTab) : 'appearance';
  if (tab === 'relay' && cloud) tab = 'about';

  const tabs: { key: SettingsTab; label: string; icon: LucideIcon }[] = [
    { key: 'appearance', label: 'Appearance', icon: Palette },
    { key: 'features', label: 'Feature flags', icon: SlidersHorizontal },
    { key: 'general', label: 'General', icon: Settings2 },
    { key: 'security', label: 'Security', icon: ShieldCheck },
    ...(!cloud ? [{ key: 'relay' as SettingsTab, label: 'Relay', icon: Cloud }] : []),
    { key: 'about', label: 'About', icon: Info },
  ];

  return (
    <div className="page settings-page">
      <PageHeader
        title="Settings"
        subtitle={
          cloud
            ? 'Customize your view and manage this agent through the relay tunnel.'
            : 'Make Lantern yours: appearance, feature flags, defaults, security and relay access.'
        }
      />
      <div className="tabs settings-tabs">
        {tabs.map((t) => {
          const Icon = t.icon;
          return (
            <button
              key={t.key}
              type="button"
              className={cx('tab', tab === t.key && 'is-active')}
              onClick={() => navigate('settings', t.key)}
            >
              <Icon size={16} /> {t.label}
              {t.key === 'relay' && !features.cloud_relay && <span className="tab-lock">off</span>}
            </button>
          );
        })}
      </div>

      {tab === 'appearance' && <AppearanceTab />}
      {tab === 'features' && <FeaturesTab />}
      {tab === 'general' && <GeneralTab />}
      {tab === 'security' && <SecurityTab />}
      {tab === 'relay' && !cloud && <RelayTab />}
      {tab === 'about' && <AboutTab />}
    </div>
  );
}
