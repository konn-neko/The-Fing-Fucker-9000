// Shared API types. Field names match the Rust serde JSON (snake_case).

export interface UserInfo {
  id: string;
  username: string;
  role: string;
}

export interface FeatureFlags {
  [key: string]: boolean;
  mdns: boolean;
  ssdp: boolean;
  netbios: boolean;
  ping_sweep: boolean;
  port_scanning: boolean;
  banner_grab: boolean;
  http_fingerprint: boolean;
  tool_ping: boolean;
  tool_traceroute: boolean;
  tool_dns: boolean;
  tool_whois: boolean;
  tool_portscan: boolean;
  tool_wol: boolean;
  speedtest: boolean;
  stun: boolean;
  nat_mapping: boolean;
  schedules: boolean;
  webhooks: boolean;
  prometheus: boolean;
  cloud_relay: boolean;
  dashboard_pulse: boolean;
  topology_map: boolean;
  advanced_scan_options: boolean;
}

export interface BootstrapInfo {
  mode: 'agent' | 'relay';
  app_name: string;
  version: string;
  auth_enabled: boolean;
  auth_disabled: boolean;
  needs_setup: boolean;
  authenticated: boolean;
  user: UserInfo | null;
  features: FeatureFlags;
}

export interface SystemMeta {
  version: string;
  mode: 'agent' | 'relay';
  os: string;
  os_label: string;
  arch: string;
  hostname: string;
  data_dir: string;
  oui_vendors: number;
  started_at: number;
  uptime_secs: number;
  auth_enabled: boolean;
  trust_proxy: boolean;
  public_url: string | null;
  network_name: string;
  default_profile: string;
  features: FeatureFlags;
  relay: RelayStatus;
}

export interface PortInfo {
  port: number;
  protocol: string;
  service: string;
  banner: string | null;
}

export interface ServiceInfo {
  kind: string;
  name: string;
  port: number | null;
  hostname: string | null;
  model: string | null;
  manufacturer: string | null;
  txt: Record<string, string>;
}

export interface Device {
  id: string;
  mac: string | null;
  ip: string | null;
  ipv6: string[];
  hostname: string | null;
  name: string;
  vendor: string | null;
  device_type: string;
  type_override: string | null;
  os_guess: string | null;
  model: string | null;
  http_title: string | null;
  open_ports: PortInfo[];
  services: ServiceInfo[];
  discovery_sources: string[];
  is_gateway: boolean;
  is_self: boolean;
  is_randomized_mac: boolean;
  online: boolean;
  first_seen: number;
  last_seen: number;
  trusted: boolean | null;
  favorite: boolean;
  ignored: boolean;
  notes: string;
  tags: string[];
  custom_icon: string | null;
  custom_color: string | null;
}

export interface DevicePatch {
  name?: string;
  type_override?: string;
  trusted?: boolean | null;
  favorite?: boolean;
  ignored?: boolean;
  notes?: string;
  tags?: string[];
  custom_icon?: string | null;
  custom_color?: string | null;
  clear_type_override?: boolean;
}

export interface ScanProfile {
  id: string;
  name: string;
  description: string;
  builtin: boolean;
  kind: string;
  ports: string;
  ping: boolean;
  passive_arp: boolean;
  mdns: boolean;
  ssdp: boolean;
  netbios: boolean;
  reverse_dns: boolean;
  banner_grab: boolean;
  http_fingerprint: boolean;
  timeout_ms: number;
  concurrency: number;
  target: string | null;
  max_hosts: number;
}

export interface ScanProgress {
  phase: string;
  percent: number;
  message: string;
  hosts_found: number;
  hosts_total: number;
  open_ports: number;
}

export interface ScanRecord {
  id: string;
  profile_id: string;
  profile_name: string;
  kind: string;
  targets: string[];
  status: 'queued' | 'running' | 'done' | 'failed' | 'cancelled' | string;
  created_at: number;
  started_at: number | null;
  finished_at: number | null;
  progress: ScanProgress;
  devices_found: number;
  devices_online: number;
  devices_new: number;
  error: string | null;
  triggered_by: string;
}

export interface PendingScan {
  profile_id?: string;
  profile?: ScanProfile;
  targets?: string[];
}

export interface EventRecord {
  id: string;
  kind: string;
  severity: 'info' | 'success' | 'warning' | 'critical' | string;
  title: string;
  message: string;
  device_id: string | null;
  created_at: number;
  read: boolean;
  data: unknown;
}

export interface Schedule {
  id: string;
  name: string;
  kind?: 'scan' | 'speedtest' | string;
  profile_id: string;
  target: string | null;
  interval_minutes: number;
  daily_time?: string | null;
  utc_offset_minutes?: number | null;
  enabled: boolean;
  created_at: number;
  last_run_at: number | null;
  next_run_at: number | null;
}

export type WebhookFormat = 'json' | 'slack' | 'discord' | 'ntfy';

export interface Webhook {
  id: string;
  name: string;
  url: string;
  secret: string | null;
  format?: WebhookFormat | string;
  events: string[];
  enabled: boolean;
  created_at: number;
  last_status: string | null;
  last_triggered_at: number | null;
}

export interface WebhookInput {
  name: string;
  url: string;
  secret?: string | null;
  clear_secret?: boolean;
  format?: WebhookFormat | string | null;
  events: string[];
  enabled: boolean;
}

export interface WebhookDelivery {
  id: string;
  webhook_id: string;
  event_kind: string;
  event_id: string;
  ok: boolean;
  status: string;
  attempts: number;
  duration_ms: number;
  created_at: number;
}

export interface DeviceUptime {
  device_id: string;
  days: number;
  since: number;
  now: number;
  online: boolean;
  uptime_percent: number | null;
  samples: { ts: number; online: boolean }[];
}

export interface SpeedTestResult {
  id: string;
  created_at: number;
  download_mbps: number;
  upload_mbps: number;
  ping_ms: number;
  jitter_ms: number;
  bytes_downloaded: number;
  bytes_uploaded: number;
  download_duration_ms: number;
  upload_duration_ms: number;
  server: string;
}

export interface InterfaceInfo {
  name: string;
  mac: string | null;
  ipv4: string[];
  ipv6: string[];
  cidr: string | null;
  gateway: string | null;
  is_loopback: boolean;
  is_private: boolean;
}

export interface WifiInfo {
  interface: string;
  ssid: string;
  signal_percent: number | null;
  signal_dbm: number | null;
  channel: string | null;
  security: string | null;
}

export interface NetworkInfo {
  hostname: string;
  os: string;
  os_label: string;
  arch: string;
  interfaces: InterfaceInfo[];
  gateway: string | null;
  dns_servers: string[];
  public_ip: string | null;
  public_ip_source: string | null;
  wifi: WifiInfo | null;
  primary_interface: string | null;
  primary_ip: string | null;
  subnet: string | null;
  local_mac: string | null;
  collected_at: number;
}

export interface StunServerResult {
  server: string;
  mapped_address: string | null;
  local_address: string | null;
  response_from: string | null;
  rtt_ms: number | null;
  error: string | null;
}

export interface StunReport {
  tested_at: number;
  mapped_address: string | null;
  local_address: string | null;
  public_ip: string | null;
  nat_type: string;
  consistent_mapping: boolean;
  note: string;
  servers: StunServerResult[];
}

export interface NetworkBundle {
  info: NetworkInfo;
  stun: StunReport | null;
}

export interface PortMappingResult {
  ok: boolean;
  method: string;
  protocol: string;
  internal_port: number;
  external_port: number | null;
  external_ip: string | null;
  lifetime_secs: number;
  message: string;
  url: string | null;
}

export interface ToolResult<T = unknown> {
  ok: boolean;
  summary: string;
  output: string;
  data: T | null;
  duration_ms: number;
}

export interface PingResult {
  host: string;
  resolved_ip: string | null;
  sent: number;
  received: number;
  loss_percent: number;
  min_ms: number | null;
  avg_ms: number | null;
  max_ms: number | null;
  ttl: number | null;
  output: string;
}

export interface TracerouteHop {
  hop: number;
  host: string | null;
  raw: string;
}

export interface TracerouteResult {
  host: string;
  hops: TracerouteHop[];
  output: string;
}

export interface DnsAnswer {
  record_type: string;
  value: string;
  ttl: number | null;
}

export interface DnsResult {
  name: string;
  record_type: string;
  answers: DnsAnswer[];
  duration_ms: number;
}

export interface PortScanResult {
  host: string;
  resolved_ip: string | null;
  scanned: number;
  duration_ms: number;
  ports: PortInfo[];
}

export interface WhoisResult {
  query: string;
  server: string;
  output: string;
}

export interface RelayStatus {
  configured: boolean;
  enabled: boolean;
  connected: boolean;
  relay_url: string | null;
  agent_id: string | null;
  agent_name: string | null;
  last_error: string | null;
  last_connected_at: number | null;
  has_token: boolean;
}

export interface AgentMeta {
  name: string;
  version: string;
  os: string;
  arch: string;
  hostname: string;
  local_ips: string[];
  gateway: string | null;
  subnet: string | null;
  public_ip: string | null;
  stun_mapped: string | null;
  nat_type: string | null;
  device_count: number | null;
}

export interface RelayAgent {
  id: string;
  name: string;
  online: boolean;
  created_at: number;
  last_seen_at: number | null;
  connected_at: number | null;
  meta: AgentMeta;
}

export interface RelayEnrollResponse {
  agent: RelayAgent;
  token: string;
  enroll_command: string;
}

export interface ApiTokenInfo {
  id: string;
  name: string;
  prefix: string;
  scope?: 'full' | 'read' | string;
  expires_at?: number | null;
  created_at: number;
  last_used_at: number | null;
}

export interface ApiSessionInfo {
  id: string;
  created_at: number;
  expires_at: number;
  current: boolean;
}

export interface ImportResult {
  ok: boolean;
  imported: Record<string, number>;
  skipped: Record<string, number>;
}

export interface GeneralSettings {
  network_name: string;
  default_profile: string;
  scan_retention_days: number;
  event_retention_days: number;
  speedtest_retention_days: number;
}

export interface DashboardSummary {
  network_name: string;
  devices_total: number;
  devices_online: number;
  devices_offline: number;
  untrusted: number;
  new_this_week: number;
  favorites: number;
  unread_events: number;
  type_counts: Record<string, number>;
  recent_events: EventRecord[];
  latest_scan: ScanRecord | null;
  running_scan: ScanRecord | null;
  latest_speedtest: SpeedTestResult | null;
  network: NetworkInfo;
  public_ip: string | null;
  stun: StunReport | null;
  relay: RelayStatus;
  version: string;
  hostname: string;
}

export interface LiveEvent {
  kind: string;
  data: unknown;
  at: number;
}
