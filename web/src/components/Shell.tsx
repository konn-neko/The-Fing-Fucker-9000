import { useEffect, useRef, useState, type ReactNode } from 'react';
import {
  Bell,
  ChevronDown,
  Cloud,
  Gauge,
  LayoutDashboard,
  LogOut,
  Menu,
  MonitorSmartphone,
  Moon,
  Network,
  PanelLeftClose,
  PanelLeftOpen,
  Palette,
  Radar,
  Search,
  Settings,
  Sun,
  X,
  type LucideIcon,
} from 'lucide-react';
import { useApp, type Page } from '../context';
import { BrandMark } from './BrandMark';
import { resolveTheme } from '../appearance';
import { cx } from '../utils';

interface NavItem {
  page: Page;
  label: string;
  icon: LucideIcon;
  flag?: string;
}

const NAV: NavItem[] = [
  { page: 'dashboard', label: 'Dashboard', icon: LayoutDashboard },
  { page: 'devices', label: 'Devices', icon: MonitorSmartphone },
  { page: 'scans', label: 'Scan center', icon: Radar },
  { page: 'network', label: 'Network', icon: Network },
  { page: 'speedtest', label: 'Speed test', icon: Gauge, flag: 'speedtest' },
  { page: 'activity', label: 'Activity', icon: Bell },
  { page: 'settings', label: 'Settings', icon: Settings },
];

export function Shell({
  children,
  unread,
  onOpenPalette,
}: {
  children: ReactNode;
  unread: number;
  onOpenPalette: () => void;
}) {
  const app = useApp();
  const { route, navigate, live, bootstrap, cloud, appearance, setAppearance, features, refreshBootstrap } = app;
  const [mobileOpen, setMobileOpen] = useState(false);
  const [menuOpen, setMenuOpen] = useState(false);
  const menuRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    setMobileOpen(false);
    setMenuOpen(false);
  }, [route.page, route.sub]);

  useEffect(() => {
    if (!menuOpen) return;
    const onDown = (e: MouseEvent) => {
      if (menuRef.current && !menuRef.current.contains(e.target as Node)) setMenuOpen(false);
    };
    document.addEventListener('mousedown', onDown);
    return () => document.removeEventListener('mousedown', onDown);
  }, [menuOpen]);

  const collapsed = appearance.sidebar === 'icons';
  const user = bootstrap.user;
  const initials = (user?.username || 'A').slice(0, 2).toUpperCase();
  const resolved = resolveTheme(appearance.theme);
  const isDark = resolved !== 'light';

  const logout = async () => {
    if (cloud) {
      await cloud.onLogout();
      return;
    }
    try {
      await fetch('/api/auth/logout', { method: 'POST', credentials: 'same-origin' });
    } catch {
      // Even if the request fails, refreshing bootstrap will show the real state.
    }
    window.location.hash = '';
    await refreshBootstrap().catch(() => {});
  };

  const toggleTheme = () => {
    setAppearance({ ...appearance, theme: isDark ? 'light' : 'dark' });
  };

  const toggleSidebar = () => {
    setAppearance({ ...appearance, sidebar: collapsed ? 'expanded' : 'icons' });
  };

  const items = NAV.filter((n) => !n.flag || features[n.flag]);

  const go = (page: Page, sub?: string) => {
    navigate(page, sub);
    setMobileOpen(false);
  };

  return (
    <div className="app-shell">
      <div
        className={cx('sidebar-scrim', mobileOpen && 'is-visible')}
        onClick={() => setMobileOpen(false)}
        aria-hidden="true"
      />
      <aside className={cx('sidebar', mobileOpen && 'is-open')} aria-label="Main navigation">
        <div className="sidebar-brand">
          <button type="button" className="brand-btn" onClick={() => go(cloud ? 'dashboard' : 'dashboard')} title="Lantern">
            <BrandMark size={34} />
            <span className="brand-text">
              <strong>Lantern</strong>
              <small>{cloud ? 'via relay' : bootstrap.mode === 'relay' ? 'relay' : 'agent'}</small>
            </span>
          </button>
          <button type="button" className="icon-btn sidebar-close-mobile" onClick={() => setMobileOpen(false)} aria-label="Close menu">
            <X size={18} />
          </button>
        </div>

        <nav className="sidebar-nav">
          {cloud && (
            <>
              <div className="nav-label">Relay</div>
              <button type="button" className="nav-item nav-back" onClick={() => cloud.onBack()} title="Back to fleet">
                <Cloud size={18} />
                <span className="nav-text">Back to fleet</span>
              </button>
              <div className="cloud-agent-chip" title={`Connected through relay: ${cloud.agentName}`}>
                <span className="dot dot-online" />
                <span className="nav-text">{cloud.agentName}</span>
              </div>
            </>
          )}
          <div className="nav-label">Explore</div>
          {items.map((item) => {
            const Icon = item.icon;
            const active = route.page === item.page;
            return (
              <button
                key={item.page}
                type="button"
                className={cx('nav-item', active && 'is-active')}
                onClick={() => go(item.page)}
                aria-current={active ? 'page' : undefined}
                title={item.label}
              >
                <Icon size={18} />
                <span className="nav-text">{item.label}</span>
                {item.page === 'activity' && unread > 0 && <span className="nav-badge">{unread > 99 ? '99+' : unread}</span>}
              </button>
            );
          })}
        </nav>

        <div className="sidebar-foot">
          <div className="sidebar-status" title={live.connected ? 'Live updates connected' : 'Reconnecting to live updates'}>
            <span className={cx('dot', live.connected ? 'dot-online' : 'dot-warn')} />
            <div className="nav-text sidebar-status-text">
              <strong>{cloud ? 'Cloud tunnel' : live.connected ? 'Self-hosted · live' : 'Reconnecting…'}</strong>
              <small>{cloud ? cloud.agentName : bootstrap.mode === 'relay' ? 'Relay control plane' : 'On this device'}</small>
            </div>
          </div>

          <div className="sidebar-user" ref={menuRef}>
            <button
              type="button"
              className="user-btn"
              onClick={() => setMenuOpen((v) => !v)}
              aria-expanded={menuOpen}
              title={user?.username || 'Account'}
            >
              <span className="avatar">{initials}</span>
              <span className="user-meta nav-text">
                <strong>{user?.username || 'Admin'}</strong>
                <small>{user?.role || 'administrator'}</small>
              </span>
              <ChevronDown size={15} className="nav-text user-chevron" />
            </button>
            {menuOpen && (
              <div className="user-menu" role="menu">
                <div className="user-menu-head">
                  <strong>{user?.username || 'Admin'}</strong>
                  <span>{bootstrap.mode === 'relay' ? 'Relay account' : 'Agent account'}</span>
                </div>
                <button type="button" role="menuitem" onClick={() => go('settings', 'appearance')}>
                  <Palette size={15} /> Appearance
                </button>
                <button type="button" role="menuitem" onClick={toggleTheme}>
                  {isDark ? <Sun size={15} /> : <Moon size={15} />} Switch to {isDark ? 'light' : 'dark'} theme
                </button>
                {cloud && (
                  <button type="button" role="menuitem" onClick={() => cloud.onBack()}>
                    <Cloud size={15} /> Back to fleet
                  </button>
                )}
                <div className="user-menu-sep" />
                <button type="button" role="menuitem" className="danger-text" onClick={logout}>
                  <LogOut size={15} /> Log out
                </button>
              </div>
            )}
          </div>

          <button
            type="button"
            className="sidebar-collapse"
            onClick={toggleSidebar}
            title={collapsed ? 'Expand sidebar' : 'Collapse sidebar'}
          >
            {collapsed ? <PanelLeftOpen size={17} /> : <PanelLeftClose size={17} />}
            <span className="nav-text">Collapse sidebar</span>
          </button>
        </div>
      </aside>

      <div className="main-col">
        <header className="topbar">
          <button type="button" className="icon-btn mobile-menu-btn" onClick={() => setMobileOpen(true)} aria-label="Open menu">
            <Menu size={20} />
          </button>
          <button type="button" className="cmd-trigger" onClick={onOpenPalette} aria-label="Search or jump to">
            <Search size={16} />
            <span>Search devices, pages, actions…</span>
            <kbd>Ctrl K</kbd>
          </button>
          <div className="topbar-right">
            <span className={cx('live-pill', live.connected ? 'is-live' : 'is-offline')} title={live.connected ? 'Receiving live updates' : 'Live updates disconnected'}>
              <span className="live-dot" />
              <span>{live.connected ? 'Live' : 'Reconnecting'}</span>
            </span>
            <button type="button" className="icon-btn topbar-bell" onClick={() => go('activity')} aria-label={`Activity${unread ? `, ${unread} unread` : ''}`} title="Activity">
              <Bell size={18} />
              {unread > 0 && <span className="bell-badge">{unread > 99 ? '99+' : unread}</span>}
            </button>
          </div>
        </header>
        <main className="content">{children}</main>
      </div>
    </div>
  );
}
