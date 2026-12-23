import type { Device } from '../types';
import { DeviceIcon, displayName, typeColor } from '../deviceMeta';
import { BrandMark } from './BrandMark';

function prioritySort(a: Device, b: Device): number {
  return (
    Number(b.is_gateway) - Number(a.is_gateway) ||
    Number(b.favorite) - Number(a.favorite) ||
    Number(b.online) - Number(a.online) ||
    displayName(a).localeCompare(displayName(b))
  );
}

interface MapNode {
  device: Device;
  x: number;
  y: number;
}

function pulseLayout(nodes: Device[]): MapNode[] {
  const n = nodes.length;
  return nodes.map((device, i) => {
    const angle = -Math.PI / 2 + (i / Math.max(n, 1)) * Math.PI * 2;
    const crowded = n > 5;
    const r = crowded ? (i % 2 === 0 ? 0.64 : 1) : n === 1 ? 0.84 : 0.84;
    return {
      device,
      x: 50 + Math.cos(angle) * 36 * r,
      y: 50 + Math.sin(angle) * 33 * r,
    };
  });
}

/**
 * Dashboard hero visual: the agent at the centre, devices orbiting it. Nodes are
 * real buttons so a device can be opened straight from the map.
 */
export function NetworkPulse({
  devices,
  networkName,
  onlineCount,
  onSelect,
}: {
  devices: Device[];
  networkName: string;
  onlineCount: number;
  onSelect: (id: string) => void;
}) {
  const self = devices.find((d) => d.is_self);
  const others = devices.filter((d) => !d.is_self).sort(prioritySort);
  const shown = others.slice(0, 12);
  const extra = others.length - shown.length;
  const nodes = pulseLayout(shown);
  return (
    <div className="pulse-wrap">
      <div className="pulse-rings" aria-hidden="true">
        <span className="pulse-ring ring-1" />
        <span className="pulse-ring ring-2" />
        <span className="pulse-ring ring-3" />
      </div>
      <svg className="map-lines" viewBox="0 0 100 100" preserveAspectRatio="none" aria-hidden="true">
        {nodes.map((n) => (
          <line
            key={n.device.id}
            x1="50"
            y1="50"
            x2={n.x}
            y2={n.y}
            stroke="var(--border-strong)"
            strokeWidth="1"
            strokeDasharray="2 4"
            vectorEffect="non-scaling-stroke"
          />
        ))}
      </svg>

      <button
        type="button"
        className="pulse-core"
        onClick={() => self && onSelect(self.id)}
        title={self ? `Open ${displayName(self)}` : networkName}
      >
        <span className="pulse-core-mark">
          <BrandMark size={38} />
          <span className="pulse-core-halo" aria-hidden="true" />
        </span>
        <span className="pulse-core-name">{networkName || 'My network'}</span>
        <span className="pulse-core-sub">
          <span className="dot dot-online" /> {onlineCount} online
        </span>
      </button>

      {nodes.map(({ device, x, y }) => {
        const color = device.custom_color || typeColor(device.device_type);
        return (
          <button
            key={device.id}
            type="button"
            className={`map-node pulse-node${device.online ? '' : ' is-offline'}`}
            style={{ left: `${x}%`, top: `${y}%` }}
            onClick={() => onSelect(device.id)}
            title={`${displayName(device)}${device.ip ? ` · ${device.ip}` : ''}${device.online ? '' : ' · offline'}`}
          >
            <span
              className="map-node-bubble"
              style={{ color, background: `${color}1f`, borderColor: `${color}55` }}
            >
              <DeviceIcon type={device.device_type} customIcon={device.custom_icon} size={19} />
              {device.is_gateway && <span className="node-badge" title="Gateway">GW</span>}
              <span className={`node-status${device.online ? ' is-on' : ''}`} />
            </span>
            <span className="map-node-label">{displayName(device)}</span>
          </button>
        );
      })}

      {extra > 0 && <span className="map-more">+{extra} more</span>}
      <span className="map-hint">Tap a node to inspect the device</span>
    </div>
  );
}

/**
 * Network page topology: gateway(s) on the inner ring, everything else around
 * the outside, with the agent at the centre.
 */
export function TopologyMap({
  devices,
  networkName,
  onSelect,
}: {
  devices: Device[];
  networkName: string;
  onSelect: (id: string) => void;
}) {
  const self = devices.find((d) => d.is_self);
  const gateways = devices.filter((d) => d.is_gateway && !d.is_self).sort(prioritySort).slice(0, 4);
  const others = devices.filter((d) => !d.is_gateway && !d.is_self).sort(prioritySort);
  const shownOthers = others.slice(0, 26);
  const extra = others.length - shownOthers.length;
  const totalShown = gateways.length + shownOthers.length;

  const nodes: MapNode[] = [];
  gateways.forEach((device, i) => {
    const angle = -Math.PI / 2 + (gateways.length === 1 ? 0 : (i - (gateways.length - 1) / 2) * 0.55);
    nodes.push({ device, x: 50 + Math.cos(angle) * 21, y: 50 + Math.sin(angle) * 21 });
  });
  shownOthers.forEach((device, i) => {
    const n = shownOthers.length;
    const start = -Math.PI / 2 + 0.5;
    const angle = start + (i / Math.max(n, 1)) * Math.PI * 2;
    const crowded = n > 13;
    const r = crowded ? (i % 2 === 0 ? 0.94 : 0.7) : Math.max(n, 1) <= 3 ? 0.68 : 0.92;
    nodes.push({
      device,
      x: 50 + Math.cos(angle) * 37 * r,
      y: 50 + Math.sin(angle) * 36 * r,
    });
  });

  return (
    <div className="topo-shell">
      <div className="topo-wrap">
        <div className="topo-rings" aria-hidden="true">
          <span className="topo-ring topo-ring-1" />
          <span className="topo-ring topo-ring-2" />
        </div>
        <svg className="map-lines" viewBox="0 0 100 100" preserveAspectRatio="none" aria-hidden="true">
          {nodes.map((n) => (
            <line
              key={n.device.id}
              x1="50"
              y1="50"
              x2={n.x}
              y2={n.y}
              stroke={n.device.is_gateway ? 'var(--accent)' : 'var(--border-strong)'}
              strokeOpacity={n.device.online ? 0.65 : 0.3}
              strokeWidth="1"
              strokeDasharray={n.device.online ? undefined : '3 5'}
              vectorEffect="non-scaling-stroke"
            />
          ))}
        </svg>

        <button
          type="button"
          className="topo-core"
          onClick={() => self && onSelect(self.id)}
          title={self ? `Open ${displayName(self)}` : networkName}
        >
          <BrandMark size={30} />
          <span className="topo-core-text">
            <strong>{networkName || 'My network'}</strong>
            <small>{self?.hostname || 'Lantern agent'}</small>
          </span>
        </button>

        {nodes.map(({ device, x, y }) => {
          const color = device.custom_color || typeColor(device.device_type);
          return (
            <button
              key={device.id}
              type="button"
              className={`map-node topo-node${device.online ? '' : ' is-offline'}${device.is_gateway ? ' is-gateway' : ''}`}
              style={{ left: `${x}%`, top: `${y}%` }}
              onClick={() => onSelect(device.id)}
              title={`${displayName(device)}${device.ip ? ` · ${device.ip}` : ''}${device.is_gateway ? ' · gateway' : ''}${device.online ? '' : ' · offline'}`}
            >
              <span
                className="map-node-bubble"
                style={{ color, background: `${color}1f`, borderColor: device.is_gateway ? 'var(--accent)' : `${color}55` }}
              >
                <DeviceIcon type={device.device_type} customIcon={device.custom_icon} size={18} />
                <span className={`node-status${device.online ? ' is-on' : ''}`} />
              </span>
              <span className="map-node-label">{displayName(device)}</span>
            </button>
          );
        })}

        {totalShown === 0 && (
          <div className="topo-empty">
            <strong>No devices mapped yet</strong>
            <span>Run a scan to light up your network.</span>
          </div>
        )}
        {extra > 0 && <span className="map-more">+{extra} more on the Devices page</span>}
      </div>
      <div className="topo-legend">
        <span><i className="legend-dot legend-core" /> Agent</span>
        <span><i className="legend-dot legend-gateway" /> Gateway</span>
        <span><i className="legend-dot legend-online" /> Online</span>
        <span><i className="legend-dot legend-offline" /> Offline</span>
        {extra > 0 && <span className="muted">Showing {totalShown} of {totalShown + extra} devices</span>}
      </div>
    </div>
  );
}
