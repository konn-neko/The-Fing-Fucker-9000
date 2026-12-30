import {
  CheckCircle2,
  ShieldAlert,
  Gauge,
  Info,
  PlusCircle,
  Radar,
  Send,
  Settings,
  Wifi,
  WifiOff,
  type LucideIcon,
} from 'lucide-react';

export interface EventMeta {
  icon: LucideIcon;
  tone: 'info' | 'success' | 'warning' | 'danger';
}

export function eventMeta(kind: string, severity?: string): EventMeta {
  let icon: LucideIcon = Info;
  if (kind === 'device.new') icon = PlusCircle;
  else if (kind === 'device.ports') icon = ShieldAlert;
  else if (kind === 'device.offline') icon = WifiOff;
  else if (kind === 'device.back_online') icon = Wifi;
  else if (kind.startsWith('scan.')) icon = Radar;
  else if (kind === 'speedtest.completed') icon = Gauge;
  else if (kind.startsWith('webhook.')) icon = Send;
  else if (kind.startsWith('settings.')) icon = Settings;
  else if (kind === 'device.updated') icon = CheckCircle2;

  let tone: EventMeta['tone'] = 'info';
  if (severity === 'critical') tone = 'danger';
  else if (severity === 'warning') tone = 'warning';
  else if (severity === 'success') tone = 'success';
  else if (kind === 'scan.failed' || kind.includes('failed')) tone = 'danger';
  else if (kind === 'device.offline') tone = 'warning';
  return { icon, tone };
}

export const EVENT_KIND_FILTERS: { value: string; label: string }[] = [
  { value: 'all', label: 'All events' },
  { value: 'device.new', label: 'New devices' },
  { value: 'device.offline', label: 'Went offline' },
  { value: 'device.back_online', label: 'Back online' },
  { value: 'device.ports', label: 'New open ports' },
  { value: 'scan', label: 'Scans' },
  { value: 'speedtest', label: 'Speed tests' },
  { value: 'system', label: 'System' },
];

export function matchesKindFilter(kind: string, filter: string): boolean {
  if (filter === 'all') return true;
  if (filter === 'scan') return kind.startsWith('scan.');
  if (filter === 'speedtest') return kind.startsWith('speedtest.');
  if (filter === 'system') return kind.startsWith('settings.') || kind.startsWith('system') || kind.startsWith('webhook.');
  return kind === filter;
}
