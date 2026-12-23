import { useCallback, useEffect, useMemo, useRef, useState, type FormEvent } from 'react';
import {
  Activity,
  ArrowRight,
  BookOpen,
  Check,
  CircleAlert,
  Copy,
  ExternalLink,
  Globe,
  Lock,
  Network as NetworkIcon,
  Power,
  RefreshCw,
  Route,
  ShieldAlert,
  ShieldCheck,
  Wifi,
  Zap,
  type LucideIcon,
} from 'lucide-react';
import { useApp, useLiveRefresh } from '../context';
import type {
  Device,
  DnsResult,
  GeneralSettings,
  InterfaceInfo,
  NetworkBundle,
  PingResult,
  PortMappingResult,
  PortScanResult,
  StunReport,
  ToolResult,
} from '../types';
import { errorMessage } from '../api';
import { isValidMac } from '../utils';
import {
  Badge,
  CopyButton,
  ErrorBox,
  FeatureOff,
  Field,
  LoadingBlock,
  PageHeader,
  Spinner,
} from '../components/Common';
import { TopologyMap } from '../components/NetworkMap';

type SubTab = 'overview' | 'tools' | 'nat';
type ToolKey = 'ping' | 'traceroute' | 'dns' | 'portscan' | 'whois' | 'wol';

interface ToolDef {
  key: ToolKey;
  label: string;
  blurb: string;
  description: string;
  icon: LucideIcon;
  flag: string;
}

const TOOL_DEFS: ToolDef[] = [
  {
    key: 'ping',
    label: 'Ping',
    blurb: 'Reachability',
    description: 'Send ICMP echo requests to check whether a host is reachable and how fast it answers.',
    icon: Activity,
    flag: 'tool_ping',
  },
  {
    key: 'traceroute',
    label: 'Traceroute',
    blurb: 'Path',
    description: 'Follow the path packets take to a host and see which router slows things down.',
    icon: Route,
    flag: 'tool_traceroute',
  },
  {
    key: 'dns',
    label: 'DNS lookup',
    blurb: 'Name records',
    description: 'Ask your DNS servers for A, AAAA, MX, TXT, NS or CNAME records.',
    icon: Globe,
    flag: 'tool_dns',
  },
  {
    key: 'portscan',
    label: 'Port scan',
    blurb: 'Open ports',
    description: 'Check which TCP ports answer on a host and read service banners.',
    icon: Zap,
    flag: 'tool_portscan',
  },
  {
    key: 'whois',
    label: 'WHOIS',
    blurb: 'Ownership',
    description: 'Look up who registered a domain name or who holds an IP range.',
    icon: BookOpen,
    flag: 'tool_whois',
  },
  {
    key: 'wol',
    label: 'Wake-on-LAN',
    blurb: 'Wake a device',
    description: 'Send a magic packet to wake a sleeping computer or server on your local network.',
    icon: Power,
    flag: 'tool_wol',
  },
];

const NAT_META: Record<string, { label: string; tone: 'success' | 'info' | 'warning' | 'danger' | 'neutral'; text: string }> = {
  open_internet: {
    label: 'Open internet',
    tone: 'success',
    text: 'This machine has a public address, or your router forwards it directly. Inbound connections can reach it without NAT.',
  },
  cone_like: {
    label: 'Cone NAT',
    tone: 'info',
    text: 'Your router keeps the same external port for a local port. Port mapping (UPnP / NAT-PMP) and hole punching usually work well.',
  },
  symmetric_like: {
    label: 'Symmetric NAT',
    tone: 'warning',
    text: 'The router picks a different external port for each destination. Direct peer-to-peer can be harder; a cloud relay is the easiest way through.',
  },
  udp_blocked: {
    label: 'UDP blocked',
    tone: 'danger',
    text: 'No STUN server answered over UDP. The network may block outbound UDP, or this machine is offline.',
  },
  unknown: {
    label: 'Unknown',
    tone: 'neutral',
    text: 'The result was mixed or unclear. Try again, or test with a single known-good STUN server.',
  },
};

function natMeta(type: string) {
  return NAT_META[type] || NAT_META.unknown;
}

function ToolResultPanel({
  tool,
  result,
  error,
  running,
}: {
  tool: ToolKey;
  result: ToolResult | null;
  error: string | null;
  running: boolean;
}) {
  const data = result?.data as Record<string, unknown> | null;
  const ping = tool === 'ping' && data && 'received' in data ? (data as unknown as PingResult) : null;
  const portscan = tool === 'portscan' && data && 'ports' in data ? (data as unknown as PortScanResult) : null;
  const dns = tool === 'dns' && data && 'answers' in data ? (data as unknown as DnsResult) : null;

  return (
    <section className="card tool-result">
      <div className="tool-result-head">
        <span className={`result-dot${running ? ' is-running' : result ? (result.ok ? ' is-ok' : ' is-fail') : ''}`} />
        <div className="tool-result-title">
          <strong>{running ? 'Working…' : result ? result.summary : error ? 'Request failed' : 'Output'}</strong>
          <small>
            {running
              ? 'Tools run from the agent, so they test the network from the agent’s point of view.'
              : result
                ? `Finished in ${result.duration_ms} ms`
                : 'Choose a tool and press its Run button.'}
          </small>
        </div>
        {result && <CopyButton text={result.output || result.summary} label="Copy" />}
      </div>

      {error && <div className="form-error">{error}</div>}

      {result && ping && (
        <div className="ping-stats">
          <div><small>Sent</small><strong>{ping.sent}</strong></div>
          <div><small>Received</small><strong>{ping.received}</strong></div>
          <div><small>Loss</small><strong>{Math.round(ping.loss_percent)}%</strong></div>
          <div><small>Average</small><strong>{ping.avg_ms != null ? `${ping.avg_ms.toFixed(1)} ms` : '—'}</strong></div>
          <div><small>Best / worst</small><strong>{ping.min_ms != null ? `${ping.min_ms.toFixed(0)} / ${ping.max_ms?.toFixed(0)} ms` : '—'}</strong></div>
          <div><small>TTL</small><strong>{ping.ttl ?? '—'}</strong></div>
        </div>
      )}

      <div className={`terminal${running ? ' is-loading' : ''}`}>
        {running ? (
          <div className="terminal-loading">
            <Spinner size={18} />
            <span>Running {TOOL_DEFS.find((t) => t.key === tool)?.label.toLowerCase()} from the agent…</span>
          </div>
        ) : result ? (
          <pre className="terminal-pre">{result.output || result.summary}</pre>
        ) : (
          <pre className="terminal-pre terminal-placeholder">
            {error ? 'See the message above.' : '$ waiting for a command\n\nPick a tool on the left, fill in the target, and press Run.'}
          </pre>
        )}
      </div>

      {result && portscan && portscan.ports.length > 0 && (
        <div className="table-wrap result-extra">
          <table className="data-table compact">
            <thead>
              <tr>
                <th>Port</th>
                <th>Service</th>
                <th>Banner</th>
              </tr>
            </thead>
            <tbody>
              {portscan.ports.map((p) => (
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

      {result && dns && dns.answers.length > 0 && (
        <div className="table-wrap result-extra">
          <table className="data-table compact">
            <thead>
              <tr>
                <th>Type</th>
                <th>Value</th>
                <th>TTL</th>
              </tr>
            </thead>
            <tbody>
              {dns.answers.map((a, i) => (
                <tr key={i}>
                  <td><Badge tone="neutral">{a.record_type}</Badge></td>
                  <td className="mono">{a.value}</td>
                  <td>{a.ttl != null ? `${a.ttl}s` : '—'}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </section>
  );
}

function PingForm({ onRun, running }: { onRun: (path: string, body: unknown) => void; running: boolean }) {
  const [host, setHost] = useState('');
  const [count, setCount] = useState('4');
  const submit = (e: FormEvent) => {
    e.preventDefault();
    onRun('/tools/ping', { host: host.trim(), count: Number(count) || 4 });
  };
  return (
    <form className="tool-form" onSubmit={submit}>
      <div className="form-grid">
        <Field label="Host or IP address" htmlFor="ping-host" className="span-2">
          <input id="ping-host" className="input mono" value={host} onChange={(e) => setHost(e.target.value)} placeholder="e.g. 192.168.1.1 or example.com" required autoFocus spellCheck={false} />
        </Field>
        <Field label="Echo requests" htmlFor="ping-count">
          <select id="ping-count" className="select" value={count} onChange={(e) => setCount(e.target.value)}>
            {[1, 2, 4, 6, 10].map((n) => (
              <option key={n} value={n}>{n} request{n === 1 ? '' : 's'}</option>
            ))}
          </select>
        </Field>
      </div>
      <button type="submit" className="btn btn-primary" disabled={running || !host.trim()}>
        {running ? <Spinner size={15} /> : <Activity size={15} />} Run ping
      </button>
    </form>
  );
}

function TracerouteForm({ onRun, running }: { onRun: (path: string, body: unknown) => void; running: boolean }) {
  const [host, setHost] = useState('');
  const [hops, setHops] = useState('30');
  const submit = (e: FormEvent) => {
    e.preventDefault();
    onRun('/tools/traceroute', { host: host.trim(), max_hops: Number(hops) || 30 });
  };
  return (
    <form className="tool-form" onSubmit={submit}>
      <div className="form-grid">
        <Field label="Destination host" htmlFor="trace-host" className="span-2" hint="A hostname or IP address, for example 1.1.1.1.">
          <input id="trace-host" className="input mono" value={host} onChange={(e) => setHost(e.target.value)} placeholder="e.g. 1.1.1.1" required autoFocus spellCheck={false} />
        </Field>
        <Field label="Maximum hops" htmlFor="trace-hops" hint="1–64. More hops take longer.">
          <input id="trace-hops" type="number" className="input" min={1} max={64} value={hops} onChange={(e) => setHops(e.target.value)} />
        </Field>
      </div>
      <button type="submit" className="btn btn-primary" disabled={running || !host.trim()}>
        {running ? <Spinner size={15} /> : <Route size={15} />} Run traceroute
      </button>
      <p className="section-hint">Traceroute can take up to a minute on slow paths. The system <span className="mono">traceroute</span> or <span className="mono">tracert</span> command is used when available.</p>
    </form>
  );
}

function DnsForm({ onRun, running }: { onRun: (path: string, body: unknown) => void; running: boolean }) {
  const [name, setName] = useState('');
  const [type, setType] = useState('A');
  const submit = (e: FormEvent) => {
    e.preventDefault();
    onRun('/tools/dns', { name: name.trim(), record_type: type });
  };
  return (
    <form className="tool-form" onSubmit={submit}>
      <div className="form-grid">
        <Field label="Domain name" htmlFor="dns-name" className="span-2">
          <input id="dns-name" className="input mono" value={name} onChange={(e) => setName(e.target.value)} placeholder="e.g. example.com" required autoFocus spellCheck={false} />
        </Field>
        <Field label="Record type" htmlFor="dns-type">
          <select id="dns-type" className="select" value={type} onChange={(e) => setType(e.target.value)}>
            {['A', 'AAAA', 'MX', 'TXT', 'NS', 'CNAME', 'ALL'].map((t) => (
              <option key={t} value={t}>{t}</option>
            ))}
          </select>
        </Field>
      </div>
      <button type="submit" className="btn btn-primary" disabled={running || !name.trim()}>
        {running ? <Spinner size={15} /> : <Globe size={15} />} Look up records
      </button>
    </form>
  );
}

const SCAN_PORT_PRESETS = ['top:32', 'top:100', 'top:1000', '1-1024', '22,80,443,445,3389'];

function PortScanForm({ onRun, running }: { onRun: (path: string, body: unknown) => void; running: boolean }) {
  const [host, setHost] = useState('');
  const [ports, setPorts] = useState('top:100');
  const submit = (e: FormEvent) => {
    e.preventDefault();
    onRun('/tools/portscan', { host: host.trim(), ports: ports.trim() || null, timeout_ms: 450 });
  };
  return (
    <form className="tool-form" onSubmit={submit}>
      <div className="form-grid">
        <Field label="Host or IP address" htmlFor="ps-host" className="span-2">
          <input id="ps-host" className="input mono" value={host} onChange={(e) => setHost(e.target.value)} placeholder="e.g. 192.168.1.20" required autoFocus spellCheck={false} />
        </Field>
        <Field label="Ports" htmlFor="ps-ports" className="span-2" hint="A number (443), comma list (22,80,443), range (1-1024), top:N, or none.">
          <input id="ps-ports" className="input mono" value={ports} onChange={(e) => setPorts(e.target.value)} placeholder="top:100" spellCheck={false} />
        </Field>
      </div>
      <div className="preset-row">
        {SCAN_PORT_PRESETS.map((p) => (
          <button key={p} type="button" className={`filter-chip sm${ports.trim() === p ? ' is-active' : ''}`} onClick={() => setPorts(p)}>
            {p}
          </button>
        ))}
      </div>
      <button type="submit" className="btn btn-primary" disabled={running || !host.trim()}>
        {running ? <Spinner size={15} /> : <Zap size={15} />} Scan ports
      </button>
    </form>
  );
}

function WhoisForm({ onRun, running }: { onRun: (path: string, body: unknown) => void; running: boolean }) {
  const [query, setQuery] = useState('');
  const submit = (e: FormEvent) => {
    e.preventDefault();
    onRun('/tools/whois', { query: query.trim() });
  };
  return (
    <form className="tool-form" onSubmit={submit}>
      <div className="form-grid">
        <Field label="Domain or IP address" htmlFor="whois-query" className="span-2" hint="WHOIS uses port 43. Some networks or registries rate-limit lookups.">
          <input id="whois-query" className="input mono" value={query} onChange={(e) => setQuery(e.target.value)} placeholder="e.g. example.com" required autoFocus spellCheck={false} />
        </Field>
      </div>
      <button type="submit" className="btn btn-primary" disabled={running || !query.trim()}>
        {running ? <Spinner size={15} /> : <BookOpen size={15} />} Run WHOIS lookup
      </button>
    </form>
  );
}

function WolForm({ onRun, running }: { onRun: (path: string, body: unknown) => void; running: boolean }) {
  const { toast } = useApp();
  const [mac, setMac] = useState('');
  const [broadcast, setBroadcast] = useState('');
  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (!isValidMac(mac)) {
      toast('Enter a MAC address like AA:BB:CC:DD:EE:FF', 'error');
      return;
    }
    onRun('/tools/wol', { mac: mac.trim(), broadcast: broadcast.trim() || null });
  };
  return (
    <form className="tool-form" onSubmit={submit}>
      <div className="form-grid">
        <Field label="MAC address" htmlFor="wol-mac" hint="Format: AA:BB:CC:DD:EE:FF or AA-BB-CC-DD-EE-FF.">
          <input id="wol-mac" className="input mono" value={mac} onChange={(e) => setMac(e.target.value)} placeholder="AA:BB:CC:DD:EE:FF" required autoFocus spellCheck={false} />
        </Field>
        <Field label="Broadcast address (optional)" htmlFor="wol-broadcast" hint="Leave empty to send on every local interface broadcast address.">
          <input id="wol-broadcast" className="input mono" value={broadcast} onChange={(e) => setBroadcast(e.target.value)} placeholder="e.g. 255.255.255.255" spellCheck={false} />
        </Field>
      </div>
      <button type="submit" className="btn btn-primary" disabled={running || !mac.trim()}>
        {running ? <Spinner size={15} /> : <Power size={15} />} Send magic packet
      </button>
      <p className="section-hint">Wake-on-LAN only works on the same local network, and the target device must have WoL enabled in its BIOS or network adapter settings.</p>
    </form>
  );
}

function InterfaceTable({ interfaces }: { interfaces: InterfaceInfo[] }) {
  return (
    <div className="table-wrap">
      <table className="data-table">
        <thead>
          <tr>
            <th>Interface</th>
            <th>IPv4</th>
            <th>IPv6</th>
            <th>MAC</th>
            <th>Subnet</th>
            <th>Gateway</th>
            <th>Flags</th>
          </tr>
        </thead>
        <tbody>
          {interfaces.map((i) => (
            <tr key={i.name}>
              <td><strong>{i.name}</strong></td>
              <td className="mono small-mono">{i.ipv4.length ? i.ipv4.join(', ') : '—'}</td>
              <td className="mono small-mono">{i.ipv6.length ? i.ipv6.join(', ') : '—'}</td>
              <td className="mono small-mono">{i.mac || '—'}</td>
              <td className="mono small-mono">{i.cidr || '—'}</td>
              <td className="mono small-mono">{i.gateway || '—'}</td>
              <td>
                <div className="badge-row">
                  {i.is_loopback && <Badge tone="neutral">loopback</Badge>}
                  {i.is_private && <Badge tone="info">private</Badge>}
                </div>
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

export function NetworkPage() {
  const { api, route, navigate, features, toast } = useApp();
  const tab: SubTab = route.sub === 'tools' ? 'tools' : route.sub === 'nat' ? 'nat' : 'overview';

  const [bundle, setBundle] = useState<NetworkBundle | null>(null);
  const [devices, setDevices] = useState<Device[]>([]);
  const [networkName, setNetworkName] = useState('');
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [refreshing, setRefreshing] = useState(false);
  const loadedOnce = useRef(false);

  const load = useCallback(
    async (initial = false) => {
      if (initial) setLoading(true);
      try {
        const [b, d, g] = await Promise.all([
          api<NetworkBundle>('/network'),
          api<Device[]>('/devices'),
          api<GeneralSettings>('/settings/general'),
        ]);
        setBundle(b);
        setDevices(d);
        setNetworkName(g.network_name);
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

  const refreshNetwork = async () => {
    setRefreshing(true);
    try {
      const b = await api<NetworkBundle>('/network', { method: 'POST' });
      setBundle(b);
      toast('Network details refreshed', 'success');
    } catch (err) {
      toast(errorMessage(err), 'error');
    } finally {
      setRefreshing(false);
    }
  };

  // ---- Tools state (kept above so it survives tab switches within the page) ----
  const availableTools = useMemo(() => TOOL_DEFS.filter((t) => features[t.flag]), [features]);
  const [tool, setTool] = useState<ToolKey>('ping');
  const [result, setResult] = useState<ToolResult | null>(null);
  const [toolError, setToolError] = useState<string | null>(null);
  const [toolRunning, setToolRunning] = useState(false);

  useEffect(() => {
    if (availableTools.length && !availableTools.some((t) => t.key === tool)) {
      setTool(availableTools[0].key);
    }
  }, [availableTools, tool]);

  const selectTool = (key: ToolKey) => {
    setTool(key);
    setResult(null);
    setToolError(null);
  };

  const runTool = async (path: string, body: unknown) => {
    setToolRunning(true);
    setToolError(null);
    setResult(null);
    try {
      const res = await api<ToolResult>(path, { method: 'POST', json: body });
      setResult(res);
    } catch (err) {
      setToolError(errorMessage(err));
    } finally {
      setToolRunning(false);
    }
  };

  // ---- NAT state ----
  const [stunServer, setStunServer] = useState('');
  const [stunBusy, setStunBusy] = useState(false);
  const [natPort, setNatPort] = useState('9000');
  const [natProtocol, setNatProtocol] = useState('tcp');
  const [natMethod, setNatMethod] = useState('auto');
  const [natLifetime, setNatLifetime] = useState('3600');
  const [natBusy, setNatBusy] = useState(false);
  const [natResult, setNatResult] = useState<PortMappingResult | null>(null);
  const [natError, setNatError] = useState<string | null>(null);

  const runStun = async (e?: FormEvent) => {
    e?.preventDefault();
    setStunBusy(true);
    try {
      const server = stunServer.trim();
      const report = await api<StunReport>('/network/stun', { method: 'POST', json: { server: server || null } });
      setBundle((b) => {
        if (!b) return b;
        const next: NetworkBundle = { ...b, stun: report };
        if (!server && report.public_ip) {
          next.info = { ...b.info, public_ip: report.public_ip, public_ip_source: 'STUN' };
        }
        return next;
      });
      toast(`NAT check finished: ${natMeta(report.nat_type).label}`, report.nat_type === 'udp_blocked' ? 'error' : 'success');
    } catch (err) {
      toast(errorMessage(err), 'error');
    } finally {
      setStunBusy(false);
    }
  };

  const runNatMap = async (e: FormEvent) => {
    e.preventDefault();
    setNatError(null);
    setNatResult(null);
    const port = Number(natPort);
    if (!Number.isInteger(port) || port < 1 || port > 65535) {
      setNatError('Port must be a whole number between 1 and 65535.');
      return;
    }
    setNatBusy(true);
    try {
      const res = await api<PortMappingResult>('/network/nat-map', {
        method: 'POST',
        json: { port, protocol: natProtocol, method: natMethod, lifetime_secs: Number(natLifetime) },
      });
      setNatResult(res);
      toast(res.ok ? res.message : `Port mapping failed: ${res.message}`, res.ok ? 'success' : 'error');
    } catch (err) {
      setNatError(errorMessage(err));
    } finally {
      setNatBusy(false);
    }
  };

  const net = bundle?.info || null;
  const stun = bundle?.stun || null;
  const stunInfo = stun ? natMeta(stun.nat_type) : null;
  const selectedTool = availableTools.find((t) => t.key === tool) || availableTools[0] || null;

  return (
    <div className="page network-page">
      <PageHeader
        title="Network"
        subtitle="Understand this network, map its devices, and diagnose problems from the agent."
        actions={
          tab === 'overview' ? (
            <button type="button" className="btn btn-secondary" onClick={() => void refreshNetwork()} disabled={refreshing}>
              <RefreshCw size={15} className={refreshing ? 'spin' : undefined} /> Refresh
            </button>
          ) : undefined
        }
      />

      <div className="tabs">
        <button type="button" className={`tab${tab === 'overview' ? ' is-active' : ''}`} onClick={() => navigate('network')}>
          <NetworkIcon size={16} /> Overview
        </button>
        <button type="button" className={`tab${tab === 'tools' ? ' is-active' : ''}`} onClick={() => navigate('network', 'tools')}>
          <Zap size={16} /> Tools
        </button>
        <button type="button" className={`tab${tab === 'nat' ? ' is-active' : ''}`} onClick={() => navigate('network', 'nat')}>
          <Globe size={16} /> STUN &amp; NAT
        </button>
      </div>

      {tab === 'overview' && (
        <>
          {loading && !bundle ? (
            <LoadingBlock label="Inspecting network interfaces…" />
          ) : error && !bundle ? (
            <ErrorBox message={error} onRetry={() => void load(true)} />
          ) : net ? (
            <>
              <div className="net-cards">
                <section className="card net-card">
                  <div className="card-head compact">
                    <div>
                      <h2>This agent</h2>
                      <p>Where Lantern is running.</p>
                    </div>
                    <span className="net-card-icon"><NetworkIcon size={18} /></span>
                  </div>
                  <dl className="info-grid">
                    <div><dt>Hostname</dt><dd>{net.hostname}</dd></div>
                    <div><dt>System</dt><dd>{net.os_label} · {net.arch}</dd></div>
                    <div>
                      <dt>Primary interface</dt>
                      <dd>{net.primary_interface || '—'}</dd>
                    </div>
                    <div>
                      <dt>Local IP</dt>
                      <dd className="mono">{net.primary_ip || '—'}{net.primary_ip && <CopyButton text={net.primary_ip} />}</dd>
                    </div>
                    <div><dt>Subnet</dt><dd className="mono">{net.subnet || '—'}</dd></div>
                    <div><dt>MAC address</dt><dd className="mono">{net.local_mac || '—'}</dd></div>
                  </dl>
                </section>

                <section className="card net-card">
                  <div className="card-head compact">
                    <div>
                      <h2>Internet &amp; DNS</h2>
                      <p>How this network meets the outside world.</p>
                    </div>
                    <span className="net-card-icon"><Globe size={18} /></span>
                  </div>
                  <dl className="info-grid">
                    <div>
                      <dt>Public IP</dt>
                      <dd className="mono">
                        {net.public_ip || 'Not detected'}
                        {net.public_ip && <CopyButton text={net.public_ip} />}
                        {net.public_ip_source && <span className="source-note">{net.public_ip_source}</span>}
                      </dd>
                    </div>
                    <div>
                      <dt>Gateway</dt>
                      <dd className="mono">{net.gateway || '—'}{net.gateway && <CopyButton text={net.gateway} />}</dd>
                    </div>
                    <div className="span-2">
                      <dt>DNS servers</dt>
                      <dd className="chip-inline">
                        {net.dns_servers.length ? net.dns_servers.map((d) => <span key={d} className="mono tag-chip static">{d}</span>) : '—'}
                      </dd>
                    </div>
                    <div className="span-2">
                      <dt>NAT behaviour</dt>
                      <dd>
                        {stun ? (
                          <button type="button" className="nat-summary-link" onClick={() => navigate('network', 'nat')}>
                            <Badge tone={stunInfo!.tone}>{stunInfo!.label}</Badge>
                            <span className="mono">{stun.mapped_address || stun.local_address || 'no mapped address'}</span>
                            <ArrowRight size={14} />
                          </button>
                        ) : (
                          <button type="button" className="link-btn" onClick={() => navigate('network', 'nat')}>
                            Run a STUN test <ArrowRight size={13} />
                          </button>
                        )}
                      </dd>
                    </div>
                  </dl>
                </section>

                <section className="card net-card">
                  <div className="card-head compact">
                    <div>
                      <h2>Wi-Fi</h2>
                      <p>Wireless link details, when available.</p>
                    </div>
                    <span className="net-card-icon"><Wifi size={18} /></span>
                  </div>
                  {net.wifi ? (
                    <>
                      <div className="wifi-head">
                        <div>
                          <small>Connected network</small>
                          <strong>{net.wifi.ssid || 'Hidden network'}</strong>
                          <span className="muted small">on {net.wifi.interface}</span>
                        </div>
                        {net.wifi.signal_percent != null && (
                          <div className="wifi-signal-value">
                            <strong>{net.wifi.signal_percent}%</strong>
                            <small>signal</small>
                          </div>
                        )}
                      </div>
                      {net.wifi.signal_percent != null && (
                        <div className="progress-track">
                          <div className="progress-fill" style={{ width: `${net.wifi.signal_percent}%` }} />
                        </div>
                      )}
                      <dl className="info-grid three">
                        <div><dt>Signal</dt><dd>{net.wifi.signal_dbm != null ? `${net.wifi.signal_dbm} dBm` : '—'}</dd></div>
                        <div><dt>Channel</dt><dd>{net.wifi.channel || '—'}</dd></div>
                        <div><dt>Security</dt><dd>{net.wifi.security || '—'}</dd></div>
                      </dl>
                    </>
                  ) : (
                    <div className="wifi-empty">
                      <Wifi size={20} />
                      <strong>No Wi-Fi details</strong>
                      <p>This machine looks wired, Wi-Fi reporting is unavailable on this platform, or the Wi-Fi feature is off.</p>
                    </div>
                  )}
                </section>
              </div>

              {features.topology_map ? (
                <section className="card topology-card">
                  <div className="card-head">
                    <div>
                      <h2>Network map</h2>
                      <p>Your agent at the centre, gateway on the inner ring, and every other known device around it. Tap a node to inspect it.</p>
                    </div>
                    <div className="card-head-actions">
                      <Badge tone="neutral">{devices.length} device{devices.length === 1 ? '' : 's'}</Badge>
                    </div>
                  </div>
                  <TopologyMap devices={devices} networkName={networkName || 'This network'} onSelect={(id) => navigate('devices', id)} />
                </section>
              ) : (
                <FeatureOff title="Network map is turned off" message="Enable the “Network map” feature flag to see a live topology of your devices." />
              )}

              <section className="card interfaces-card">
                <div className="card-head compact">
                  <div>
                    <h2>Interfaces</h2>
                    <p>Every network adapter the agent can see.</p>
                  </div>
                  <span className="muted small">Collected {new Date(net.collected_at).toLocaleTimeString()}</span>
                </div>
                <InterfaceTable interfaces={net.interfaces} />
              </section>
            </>
          ) : null}
        </>
      )}

      {tab === 'tools' && (
        <>
          {availableTools.length === 0 ? (
            <FeatureOff
              title="All diagnostic tools are turned off"
              message="Enable one or more tool feature flags (Ping, Traceroute, DNS, Port scan, WHOIS, Wake-on-LAN) to use them here."
            />
          ) : (
            <div className="tools-layout">
              <div className="tool-side">
                <div className="tool-nav" role="tablist" aria-label="Diagnostic tools">
                  {availableTools.map((t) => {
                    const Icon = t.icon;
                    return (
                      <button
                        key={t.key}
                        type="button"
                        role="tab"
                        aria-selected={selectedTool?.key === t.key}
                        className={`tool-nav-item${selectedTool?.key === t.key ? ' is-active' : ''}`}
                        onClick={() => selectTool(t.key)}
                      >
                        <span className="tool-nav-icon"><Icon size={18} /></span>
                        <span className="tool-nav-text">
                          <strong>{t.label}</strong>
                          <small>{t.blurb}</small>
                        </span>
                      </button>
                    );
                  })}
                </div>
                {selectedTool && (
                  <div className="card tool-form-card">
                    <div className="card-head compact">
                      <div>
                        <h2>{selectedTool.label}</h2>
                        <p>{selectedTool.description}</p>
                      </div>
                    </div>
                    {selectedTool.key === 'ping' && <PingForm onRun={(p, b) => void runTool(p, b)} running={toolRunning} />}
                    {selectedTool.key === 'traceroute' && <TracerouteForm onRun={(p, b) => void runTool(p, b)} running={toolRunning} />}
                    {selectedTool.key === 'dns' && <DnsForm onRun={(p, b) => void runTool(p, b)} running={toolRunning} />}
                    {selectedTool.key === 'portscan' && <PortScanForm onRun={(p, b) => void runTool(p, b)} running={toolRunning} />}
                    {selectedTool.key === 'whois' && <WhoisForm onRun={(p, b) => void runTool(p, b)} running={toolRunning} />}
                    {selectedTool.key === 'wol' && <WolForm onRun={(p, b) => void runTool(p, b)} running={toolRunning} />}
                  </div>
                )}
              </div>
              <ToolResultPanel tool={selectedTool?.key || 'ping'} result={result} error={toolError} running={toolRunning} />
            </div>
          )}
        </>
      )}

      {tab === 'nat' && (
        <>
          {!features.stun ? (
            <FeatureOff title="STUN & NAT diagnostics are turned off" message="Enable the “STUN / NAT diagnostics” feature flag to test how this network handles direct connections." />
          ) : (
            <section className="card nat-card">
              <div className="card-head">
                <div>
                  <h2>STUN &amp; NAT test</h2>
                  <p>Lantern asks public STUN servers how this network appears from outside. That tells you whether port forwarding or hole punching can work, or whether you need the cloud relay.</p>
                </div>
                <span className="net-card-icon"><Globe size={18} /></span>
              </div>
              <div className="nat-grid">
                <div className="nat-left">
                  <form onSubmit={(e) => void runStun(e)} className="nat-form">
                    <Field
                      label="STUN server (optional)"
                      htmlFor="stun-server"
                      hint="Leave empty to test against three public servers: stun.l.google.com:19302, stun.cloudflare.com:3478 and stun1.l.google.com:19302. A single server gives a limited result."
                    >
                      <div className="inline-pair">
                        <input
                          id="stun-server"
                          className="input mono"
                          value={stunServer}
                          onChange={(e) => setStunServer(e.target.value)}
                          placeholder="host:port — automatic if empty"
                          spellCheck={false}
                        />
                        <button type="submit" className="btn btn-primary" disabled={stunBusy}>
                          {stunBusy ? <Spinner size={15} /> : <RefreshCw size={15} />} {stunBusy ? 'Testing…' : 'Test NAT'}
                        </button>
                      </div>
                    </Field>
                  </form>
                  <div className="nat-explain">
                    <h3>What the result means</h3>
                    <ul>
                      <li><strong>Open internet</strong> — no NAT in the way. Inbound connections can work directly.</li>
                      <li><strong>Cone NAT</strong> — the router keeps a stable mapping. UPnP, NAT-PMP and port forwarding usually work.</li>
                      <li><strong>Symmetric NAT</strong> — the router changes the external port per destination. Hole punching is unreliable; use the cloud relay or reverse proxy.</li>
                      <li><strong>UDP blocked</strong> — STUN could not get an answer. Outbound UDP is blocked or the machine is offline.</li>
                    </ul>
                    <div className="nat-tip">
                      <Lock size={15} />
                      <span>STUN only reveals your public IP and NAT type; no device data leaves your network. The cloud relay connects outbound, so no port mapping is needed for remote access through it.</span>
                    </div>
                  </div>
                </div>
                <div className="nat-right">
                  {stun ? (
                    <div className="nat-report">
                      <div className="nat-report-head">
                        <div>
                          <small>Mapped address</small>
                          <strong className="mono">{stun.mapped_address || stun.local_address || 'No answer'}</strong>
                          <span className="muted small">local socket {stun.local_address || 'unknown'}</span>
                        </div>
                        <Badge tone={stunInfo!.tone}>{stunInfo!.label}</Badge>
                      </div>
                      <p className="nat-note">{stun.note}</p>
                      <div className="nat-report-facts">
                        <div>
                          <small>NAT type</small>
                          <strong>{stunInfo!.label}</strong>
                        </div>
                        <div>
                          <small>Consistent mapping</small>
                          <strong>{stun.consistent_mapping ? 'Yes' : 'No'}</strong>
                        </div>
                        <div>
                          <small>Public IP</small>
                          <strong className="mono">{stun.public_ip || '—'}</strong>
                        </div>
                        <div>
                          <small>Tested</small>
                          <strong>{new Date(stun.tested_at).toLocaleTimeString()}</strong>
                        </div>
                      </div>
                      <div className="table-wrap">
                        <table className="data-table compact">
                          <thead>
                            <tr>
                              <th>STUN server</th>
                              <th>Mapped address</th>
                              <th>RTT</th>
                              <th>Result</th>
                            </tr>
                          </thead>
                          <tbody>
                            {stun.servers.map((s) => (
                              <tr key={s.server}>
                                <td className="mono small-mono">{s.server}</td>
                                <td className="mono small-mono">{s.mapped_address || '—'}</td>
                                <td>{s.rtt_ms != null ? `${s.rtt_ms} ms` : '—'}</td>
                                <td>{s.error ? <span className="text-danger small">{s.error}</span> : <Badge tone="success">ok</Badge>}</td>
                              </tr>
                            ))}
                          </tbody>
                        </table>
                      </div>
                      <div className="nat-report-foot">
                        <button type="button" className="link-btn" onClick={() => navigate('network')}>
                          Back to overview <ArrowRight size={13} />
                        </button>
                      </div>
                    </div>
                  ) : (
                    <div className="nat-empty">
                      <span className="nat-empty-icon"><ShieldAlert size={24} /></span>
                      <strong>No STUN test run yet</strong>
                      <p>Press “Test NAT” to see your public mapped address, NAT behaviour and each STUN server’s reply.</p>
                    </div>
                  )}
                </div>
              </div>
            </section>
          )}

          {features.nat_mapping ? (
            <section className="card nat-map-card">
              <div className="card-head">
                <div>
                  <h2>Router port mapping (UPnP / NAT-PMP)</h2>
                  <p>Ask your router to forward a port to this agent. Handy for self-hosted access to the web UI when you cannot set up a reverse proxy or relay.</p>
                </div>
                <span className="net-card-icon"><ShieldCheck size={18} /></span>
              </div>
              <div className="nat-map-grid">
                <form className="nat-map-form" onSubmit={(e) => void runNatMap(e)}>
                  <div className="form-grid">
                    <Field label="Internal port" htmlFor="nat-port" hint="The port the agent listens on. Run it with --bind 0.0.0.0 for LAN access.">
                      <input id="nat-port" type="number" className="input" min={1} max={65535} value={natPort} onChange={(e) => setNatPort(e.target.value)} required />
                    </Field>
                    <Field label="Protocol" htmlFor="nat-proto">
                      <select id="nat-proto" className="select" value={natProtocol} onChange={(e) => setNatProtocol(e.target.value)}>
                        <option value="tcp">TCP (web UI, API)</option>
                        <option value="udp">UDP</option>
                      </select>
                    </Field>
                    <Field label="Method" htmlFor="nat-method" hint="Auto tries UPnP first, then NAT-PMP.">
                      <select id="nat-method" className="select" value={natMethod} onChange={(e) => setNatMethod(e.target.value)}>
                        <option value="auto">Auto (UPnP, then NAT-PMP)</option>
                        <option value="upnp">UPnP IGD only</option>
                        <option value="natpmp">NAT-PMP only</option>
                      </select>
                    </Field>
                    <Field label="Lease length" htmlFor="nat-life">
                      <select id="nat-life" className="select" value={natLifetime} onChange={(e) => setNatLifetime(e.target.value)}>
                        <option value="600">10 minutes</option>
                        <option value="1800">30 minutes</option>
                        <option value="3600">1 hour</option>
                        <option value="7200">2 hours</option>
                        <option value="86400">24 hours</option>
                      </select>
                    </Field>
                  </div>
                  <button type="submit" className="btn btn-primary" disabled={natBusy}>
                    {natBusy ? <Spinner size={15} /> : <ShieldCheck size={15} />} {natBusy ? 'Asking the router…' : 'Create port mapping'}
                  </button>
                  {natError && <div className="form-error">{natError}</div>}
                </form>
                <div className="nat-map-result-col">
                  {natResult ? (
                    <div className={`nat-map-result${natResult.ok ? ' is-ok' : ' is-fail'}`}>
                      <div className="nat-map-result-head">
                        <span className={`result-dot ${natResult.ok ? 'is-ok' : 'is-fail'}`} />
                        <strong>{natResult.ok ? 'Port mapping active' : 'Port mapping failed'}</strong>
                        {natResult.ok && <Badge tone="success">{natResult.method === 'natpmp' ? 'NAT-PMP' : 'UPnP'}</Badge>}
                      </div>
                      <p>{natResult.message}</p>
                      {natResult.ok && (
                        <dl className="info-grid three">
                          <div><dt>External address</dt><dd className="mono">{natResult.external_ip || '—'}:{natResult.external_port ?? natResult.internal_port}</dd></div>
                          <div><dt>Internal</dt><dd className="mono">{natProtocol.toUpperCase()} {natResult.internal_port}</dd></div>
                          <div><dt>Lease</dt><dd>{Math.round(natResult.lifetime_secs / 60)} min (auto-expires)</dd></div>
                        </dl>
                      )}
                      {natResult.ok && natResult.url && (
                        <div className="nat-map-url">
                          <span className="mono">{natResult.url}</span>
                          <CopyButton text={natResult.url} />
                          <a className="btn btn-secondary btn-sm" href={natResult.url} target="_blank" rel="noreferrer noopener">
                            <ExternalLink size={14} /> Open
                          </a>
                        </div>
                      )}
                      <p className="section-hint">
                        The mapping expires on its own. Run this again to renew it. Your ISP may still block inbound ports or put you behind carrier-grade NAT.
                      </p>
                    </div>
                  ) : (
                    <div className="nat-map-help card-inset">
                      <CircleAlert size={18} />
                      <div>
                        <strong>Exposing the agent to the internet?</strong>
                        <p>
                          Put it behind HTTPS. Prefer a reverse proxy with TLS (Caddy, nginx, Traefik) or the cloud relay, which needs no inbound ports at all. Never expose the plain HTTP admin interface to the public internet.
                        </p>
                        <button type="button" className="link-btn" onClick={() => navigate('settings', 'relay')}>
                          Set up the cloud relay instead <ArrowRight size={13} />
                        </button>
                      </div>
                    </div>
                  )}
                </div>
              </div>
            </section>
          ) : (
            <FeatureOff title="Router port mapping is turned off" message="Enable the “NAT port mapping (UPnP / NAT-PMP)” feature flag to create port forwards from here." />
          )}
        </>
      )}
    </div>
  );
}
