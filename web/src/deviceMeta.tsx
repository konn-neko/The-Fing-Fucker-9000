import {
  Box,
  Cctv,
  CircleHelp,
  Cpu,
  Gamepad2,
  HardDrive,
  Laptop,
  Lightbulb,
  Monitor,
  Printer,
  Router,
  Server,
  Smartphone,
  Speaker,
  Tablet,
  Tv,
  Watch,
  type LucideIcon,
} from 'lucide-react';

export interface DeviceTypeDef {
  key: string;
  label: string;
  color: string;
  icon: LucideIcon;
}

export const DEVICE_TYPES: DeviceTypeDef[] = [
  { key: 'phone', label: 'Phone', color: '#0ea5a3', icon: Smartphone },
  { key: 'tablet', label: 'Tablet', color: '#38bdf8', icon: Tablet },
  { key: 'laptop', label: 'Laptop', color: '#6366f1', icon: Laptop },
  { key: 'desktop', label: 'Desktop', color: '#8b5cf6', icon: Monitor },
  { key: 'computer', label: 'Computer', color: '#6474f0', icon: Monitor },
  { key: 'router', label: 'Network gear', color: '#f59e0b', icon: Router },
  { key: 'nas', label: 'Storage / NAS', color: '#14b8a6', icon: HardDrive },
  { key: 'server', label: 'Server', color: '#3b82f6', icon: Server },
  { key: 'printer', label: 'Printer', color: '#a855f7', icon: Printer },
  { key: 'camera', label: 'Camera', color: '#ef4444', icon: Cctv },
  { key: 'tv', label: 'TV / media', color: '#ec4899', icon: Tv },
  { key: 'speaker', label: 'Speaker', color: '#f97316', icon: Speaker },
  { key: 'console', label: 'Console', color: '#10b981', icon: Gamepad2 },
  { key: 'iot', label: 'IoT', color: '#84cc16', icon: Cpu },
  { key: 'smart-home', label: 'Smart home', color: '#eab308', icon: Lightbulb },
  { key: 'wearable', label: 'Wearable', color: '#22d3ee', icon: Watch },
  { key: 'unknown', label: 'Unknown', color: '#94a3b8', icon: CircleHelp },
];

const TYPE_MAP: Record<string, DeviceTypeDef> = Object.fromEntries(DEVICE_TYPES.map((t) => [t.key, t]));
const FALLBACK: DeviceTypeDef = TYPE_MAP.unknown;

export function deviceTypeDef(type: string | null | undefined): DeviceTypeDef {
  return (type && TYPE_MAP[type]) || FALLBACK;
}

export function typeLabel(type: string | null | undefined): string {
  return deviceTypeDef(type).label;
}

export function typeColor(type: string | null | undefined): string {
  return deviceTypeDef(type).color;
}

/** Custom icons a user can assign to any device. */
export const CUSTOM_ICONS: { key: string; label: string; icon: LucideIcon }[] = [
  { key: 'smartphone', label: 'Phone', icon: Smartphone },
  { key: 'tablet', label: 'Tablet', icon: Tablet },
  { key: 'laptop', label: 'Laptop', icon: Laptop },
  { key: 'monitor', label: 'Desktop', icon: Monitor },
  { key: 'router', label: 'Router', icon: Router },
  { key: 'server', label: 'Server', icon: Server },
  { key: 'storage', label: 'Storage', icon: HardDrive },
  { key: 'printer', label: 'Printer', icon: Printer },
  { key: 'camera', label: 'Camera', icon: Cctv },
  { key: 'tv', label: 'TV', icon: Tv },
  { key: 'speaker', label: 'Speaker', icon: Speaker },
  { key: 'console', label: 'Console', icon: Gamepad2 },
  { key: 'chip', label: 'IoT chip', icon: Cpu },
  { key: 'bulb', label: 'Light', icon: Lightbulb },
  { key: 'watch', label: 'Watch', icon: Watch },
  { key: 'box', label: 'Other', icon: Box },
];

const ICON_MAP: Record<string, LucideIcon> = Object.fromEntries(CUSTOM_ICONS.map((i) => [i.key, i.icon]));

export const DEVICE_COLORS: string[] = [
  '#0d9488',
  '#5b5bd6',
  '#ea5b3f',
  '#d98a1a',
  '#d6457f',
  '#3b82f6',
  '#8b5cf6',
  '#16a34a',
  '#0891b2',
  '#64748b',
];

export function DeviceIcon({
  type,
  customIcon,
  size = 18,
  strokeWidth = 2,
  className,
}: {
  type: string | null | undefined;
  customIcon?: string | null;
  size?: number;
  strokeWidth?: number;
  className?: string;
}) {
  const Icon = (customIcon && ICON_MAP[customIcon]) || deviceTypeDef(type).icon;
  return <Icon size={size} strokeWidth={strokeWidth} className={className} aria-hidden="true" />;
}

export function displayName(d: {
  name?: string | null;
  hostname?: string | null;
  ip?: string | null;
  mac?: string | null;
}): string {
  const custom = (d.name || '').trim();
  if (custom) return custom;
  const host = (d.hostname || '').trim();
  if (host) return host;
  if (d.ip) return d.ip;
  if (d.mac) return d.mac;
  return 'Unknown device';
}
