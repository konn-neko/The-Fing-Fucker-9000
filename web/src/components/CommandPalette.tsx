import { useEffect, useMemo, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import {
  Bell,
  Cloud,
  Gauge,
  LayoutDashboard,
  MonitorSmartphone,
  Moon,
  Network,
  Palette,
  Radar,
  Search,
  Settings,
  SlidersHorizontal,
  Sun,
  Zap,
  type LucideIcon,
} from 'lucide-react';
import { useApp, type Page } from '../context';
import type { Device, ScanProfile } from '../types';
import { DeviceIcon, displayName, typeColor, typeLabel } from '../deviceMeta';
import { cx } from '../utils';
import { Spinner } from './Common';

interface Cmd {
  id: string;
  group: string;
  label: string;
  hint?: string;
  icon: LucideIcon | 'device';
  device?: Device;
  run: () => void | Promise<void>;
}

export function CommandPalette({ open, onClose }: { open: boolean; onClose: () => void }) {
  const { api, navigate, features, toast, appearance, setAppearance, cloud } = useApp();
  const [query, setQuery] = useState('');
  const [active, setActive] = useState(0);
  const [devices, setDevices] = useState<Device[]>([]);
  const [loading, setLoading] = useState(false);
  const [running, setRunning] = useState<string | null>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const listRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!open) return;
    setQuery('');
    setActive(0);
    setLoading(true);
    let alive = true;
    api<Device[]>('/devices')
      .then((d) => alive && setDevices(d))
      .catch(() => alive && setDevices([]))
      .finally(() => alive && setLoading(false));
    window.setTimeout(() => inputRef.current?.focus(), 30);
    const prev = document.body.style.overflow;
    document.body.style.overflow = 'hidden';
    return () => {
      alive = false;
      document.body.style.overflow = prev;
    };
  }, [open, api]);

  const themeDark = (() => {
    const t = appearance.theme;
    if (t === 'system') return window.matchMedia('(prefers-color-scheme: dark)').matches;
    return t !== 'light';
  })();

  const quickScan = async () => {
    setRunning('quick-scan');
    try {
      let profileId = 'quick';
      try {
        const profiles = await api<ScanProfile[]>('/profiles');
        const quick =
          profiles.find((p) => p.id === 'quick') ||
          profiles.find((p) => p.kind === 'quick') ||
          profiles.find((p) => p.builtin) ||
          profiles[0];
        if (quick) profileId = quick.id;
      } catch {
        // Keep the built-in id as a fallback.
      }
      await api('/scans', { method: 'POST', json: { profile_id: profileId } });
      toast('Quick scan started', 'success');
      navigate('scans');
      onClose();
    } catch (err) {
      toast(err instanceof Error ? err.message : 'Could not start the scan', 'error');
    } finally {
      setRunning(null);
    }
  };

  const commands = useMemo<Cmd[]>(() => {
    const list: Cmd[] = [];
    const pages: { page: Page; sub?: string; label: string; icon: LucideIcon; flag?: string }[] = [
      { page: 'dashboard', label: 'Dashboard', icon: LayoutDashboard },
      { page: 'devices', label: 'Devices', icon: MonitorSmartphone },
      { page: 'scans', label: 'Scan center', icon: Radar },
      { page: 'scans', sub: 'profiles', label: 'Scan profiles', icon: SlidersHorizontal },
      { page: 'scans', sub: 'schedules', label: 'Schedules', icon: Radar, flag: 'schedules' },
      { page: 'network', label: 'Network overview', icon: Network },
      { page: 'network', sub: 'tools', label: 'Diagnostic tools', icon: Zap },
      { page: 'network', sub: 'nat', label: 'STUN & NAT', icon: Network },
      { page: 'speedtest', label: 'Speed test', icon: Gauge, flag: 'speedtest' },
      { page: 'activity', label: 'Activity & alerts', icon: Bell },
      { page: 'activity', sub: 'webhooks', label: 'Webhooks', icon: Bell, flag: 'webhooks' },
      { page: 'settings', sub: 'appearance', label: 'Settings · Appearance', icon: Palette },
      { page: 'settings', sub: 'features', label: 'Settings · Feature flags', icon: SlidersHorizontal },
      { page: 'settings', sub: 'relay', label: 'Settings · Relay connection', icon: Cloud, flag: 'cloud_relay' },
      { page: 'settings', sub: 'about', label: 'Settings · About', icon: Settings },
    ];
    for (const p of pages) {
      if (p.flag && !features[p.flag]) continue;
      list.push({
        id: `page-${p.page}-${p.sub || ''}`,
        group: 'Jump to',
        label: p.label,
        icon: p.icon,
        run: () => {
          navigate(p.page, p.sub);
          onClose();
        },
      });
    }
    list.push({
      id: 'action-quick-scan',
      group: 'Actions',
      label: 'Run a quick scan now',
      hint: 'Uses the built-in Quick profile',
      icon: Radar,
      run: quickScan,
    });
    list.push({
      id: 'action-theme',
      group: 'Actions',
      label: `Switch to ${themeDark ? 'light' : 'dark'} theme`,
      icon: themeDark ? Sun : Moon,
      run: () => {
        setAppearance({ ...appearance, theme: themeDark ? 'light' : 'dark' });
        onClose();
      },
    });
    if (cloud) {
      list.push({
        id: 'action-fleet',
        group: 'Actions',
        label: 'Back to relay fleet',
        icon: Cloud,
        run: () => {
          cloud.onBack();
          onClose();
        },
      });
    }
    for (const d of devices) {
      list.push({
        id: `device-${d.id}`,
        group: 'Devices',
        label: displayName(d),
        hint: [d.ip, typeLabel(d.device_type), d.online ? 'online' : 'offline'].filter(Boolean).join(' · '),
        icon: 'device',
        device: d,
        run: () => {
          navigate('devices', d.id);
          onClose();
        },
      });
    }
    return list;
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [devices, features, appearance.theme, cloud, themeDark, api, navigate, setAppearance, toast]);

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!q) return commands;
    return commands.filter((c) => `${c.label} ${c.hint || ''} ${c.group}`.toLowerCase().includes(q));
  }, [commands, query]);

  useEffect(() => {
    setActive(0);
  }, [query, open]);

  useEffect(() => {
    const el = listRef.current?.querySelector<HTMLElement>(`[data-idx="${active}"]`);
    el?.scrollIntoView({ block: 'nearest' });
  }, [active]);

  if (!open) return null;

  const execute = async (cmd: Cmd) => {
    if (running) return;
    await cmd.run();
  };

  const onKeyDown = (e: React.KeyboardEvent) => {
    if (e.key === 'ArrowDown') {
      e.preventDefault();
      setActive((i) => Math.min(i + 1, filtered.length - 1));
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      setActive((i) => Math.max(i - 1, 0));
    } else if (e.key === 'Enter') {
      e.preventDefault();
      const cmd = filtered[active];
      if (cmd) void execute(cmd);
    } else if (e.key === 'Escape') {
      e.preventDefault();
      onClose();
    }
  };

  let lastGroup = '';
  return createPortal(
    <div className="palette-backdrop" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div className="palette" role="dialog" aria-modal="true" aria-label="Command palette">
        <div className="palette-input-row">
          <Search size={18} />
          <input
            ref={inputRef}
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={onKeyDown}
            placeholder="Search devices, pages and actions…"
            aria-label="Search commands"
            spellCheck={false}
          />
          {loading && <Spinner size={16} />}
          <kbd>Esc</kbd>
        </div>
        <div className="palette-list" ref={listRef}>
          {filtered.length === 0 && (
            <div className="palette-empty">
              No matches for “{query}”. Try a device name, IP address, or page.
            </div>
          )}
          {filtered.map((cmd, idx) => {
            const showGroup = cmd.group !== lastGroup;
            lastGroup = cmd.group;
            const Icon = cmd.icon === 'device' ? null : cmd.icon;
            return (
              <div key={cmd.id}>
                {showGroup && <div className="palette-group">{cmd.group}</div>}
                <button
                  type="button"
                  data-idx={idx}
                  className={cx('palette-item', idx === active && 'is-active')}
                  onMouseMove={() => setActive(idx)}
                  onClick={() => void execute(cmd)}
                >
                  {cmd.icon === 'device' && cmd.device ? (
                    <span
                      className="palette-device-icon"
                      style={{
                        color: cmd.device.custom_color || typeColor(cmd.device.device_type),
                        background: `${cmd.device.custom_color || typeColor(cmd.device.device_type)}1f`,
                      }}
                    >
                      <DeviceIcon type={cmd.device.device_type} customIcon={cmd.device.custom_icon} size={16} />
                    </span>
                  ) : (
                    Icon && <Icon size={17} />
                  )}
                  <span className="palette-item-text">
                    <strong>{cmd.label}</strong>
                    {cmd.hint && <small>{cmd.hint}</small>}
                  </span>
                  {cmd.id === 'action-quick-scan' && running === 'quick-scan' && <Spinner size={14} />}
                </button>
              </div>
            );
          })}
        </div>
        <div className="palette-foot">
          <span><kbd>↑</kbd><kbd>↓</kbd> navigate</span>
          <span><kbd>Enter</kbd> open</span>
          <span><kbd>Esc</kbd> close</span>
        </div>
      </div>
    </div>,
    document.body,
  );
}
