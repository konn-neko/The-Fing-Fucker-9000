import { useId } from 'react';

export interface DonutDatum {
  label: string;
  value: number;
  color: string;
}

export function DonutChart({
  data,
  size = 164,
  thickness = 17,
  centerValue,
  centerLabel = 'devices',
}: {
  data: DonutDatum[];
  size?: number;
  thickness?: number;
  centerValue?: string | number;
  centerLabel?: string;
}) {
  const total = data.reduce((sum, d) => sum + d.value, 0);
  const r = (size - thickness) / 2;
  const c = 2 * Math.PI * r;
  let offset = 0;
  const visible = data.filter((d) => d.value > 0);
  return (
    <div className="donut" style={{ width: size, height: size }}>
      <svg width={size} height={size} viewBox={`0 0 ${size} ${size}`} role="img" aria-label="Device type breakdown">
        <circle cx={size / 2} cy={size / 2} r={r} fill="none" stroke="var(--border)" strokeWidth={thickness} />
        <g transform={`rotate(-90 ${size / 2} ${size / 2})`}>
          {visible.map((d, i) => {
            const frac = d.value / total;
            const len = Math.max(frac * c - (visible.length > 1 ? 3 : 0), 0.5);
            const dash = `${len} ${c - len}`;
            const dashOffset = -offset;
            offset += frac * c;
            return (
              <circle
                key={i}
                cx={size / 2}
                cy={size / 2}
                r={r}
                fill="none"
                stroke={d.color}
                strokeWidth={thickness}
                strokeDasharray={dash}
                strokeDashoffset={dashOffset}
                strokeLinecap="round"
              >
                <title>{`${d.label}: ${d.value}`}</title>
              </circle>
            );
          })}
        </g>
      </svg>
      <div className="donut-center">
        <strong>{centerValue ?? total}</strong>
        <span>{centerLabel}</span>
      </div>
    </div>
  );
}

export function MiniRing({
  percent,
  size = 44,
  thickness = 5,
  color,
  children,
}: {
  percent: number;
  size?: number;
  thickness?: number;
  color?: string;
  children?: React.ReactNode;
}) {
  const r = (size - thickness) / 2;
  const c = 2 * Math.PI * r;
  const p = Math.max(0, Math.min(100, percent));
  return (
    <div className="mini-ring" style={{ width: size, height: size }}>
      <svg width={size} height={size} viewBox={`0 0 ${size} ${size}`}>
        <circle cx={size / 2} cy={size / 2} r={r} fill="none" stroke="var(--border)" strokeWidth={thickness} />
        <circle
          cx={size / 2}
          cy={size / 2}
          r={r}
          fill="none"
          stroke={color || 'var(--accent)'}
          strokeWidth={thickness}
          strokeDasharray={`${(p / 100) * c} ${c}`}
          strokeLinecap="round"
          transform={`rotate(-90 ${size / 2} ${size / 2})`}
        />
      </svg>
      <div className="mini-ring-center">{children}</div>
    </div>
  );
}

export function Gauge({
  value,
  max,
  display,
  unit,
  label,
  color = 'var(--accent)',
  sub,
}: {
  value: number;
  max: number;
  display: string;
  unit: string;
  label: string;
  color?: string;
  sub?: React.ReactNode;
}) {
  const r = 62;
  const c = 2 * Math.PI * r;
  const arc = c * 0.75;
  const frac = Math.max(0, Math.min(1, max > 0 ? value / max : 0));
  return (
    <div className="gauge">
      <svg viewBox="0 0 160 160" className="gauge-svg" role="img" aria-label={`${label}: ${display} ${unit}`}>
        <circle
          cx="80"
          cy="80"
          r={r}
          fill="none"
          stroke="var(--border)"
          strokeWidth="12"
          strokeLinecap="round"
          strokeDasharray={`${arc} ${c}`}
          transform="rotate(135 80 80)"
        />
        <circle
          cx="80"
          cy="80"
          r={r}
          fill="none"
          stroke={color}
          strokeWidth="12"
          strokeLinecap="round"
          strokeDasharray={`${Math.max(arc * frac, 0.01)} ${c}`}
          transform="rotate(135 80 80)"
          className="gauge-value"
        />
        <text x="20" y="148" className="gauge-tick" textAnchor="middle">0</text>
        <text x="140" y="148" className="gauge-tick" textAnchor="middle">{max >= 1000 ? `${Math.round(max / 1000)}G` : max}</text>
      </svg>
      <div className="gauge-center">
        <div className="gauge-number">{display}</div>
        <div className="gauge-unit">{unit}</div>
        <div className="gauge-label">{label}</div>
        {sub && <div className="gauge-sub">{sub}</div>}
      </div>
    </div>
  );
}

export function Sparkline({
  values,
  width = 240,
  height = 64,
  color = 'var(--accent)',
  fill = true,
  strokeWidth = 2,
}: {
  values: number[];
  width?: number;
  height?: number;
  color?: string;
  fill?: boolean;
  strokeWidth?: number;
}) {
  const rawId = useId();
  const gid = `sp-${rawId.replace(/[^a-zA-Z0-9]/g, '')}`;
  const pad = 5;
  const n = values.length;
  if (n === 0) {
    return (
      <svg viewBox={`0 0 ${width} ${height}`} className="sparkline" preserveAspectRatio="none">
        <line x1="0" y1={height - pad} x2={width} y2={height - pad} stroke="var(--border)" strokeDasharray="4 4" vectorEffect="non-scaling-stroke" />
      </svg>
    );
  }
  const min = Math.min(...values);
  const max = Math.max(...values);
  const span = max - min || Math.max(Math.abs(max), 1);
  const pts = values.map((v, i) => {
    const x = n === 1 ? width / 2 : pad + (i / (n - 1)) * (width - pad * 2);
    const y = height - pad - ((v - min) / span) * (height - pad * 2);
    return [x, y] as const;
  });
  // With a single point, give the line a gentle horizontal shape.
  const linePts = n === 1 ? [[0, pts[0][1]], [width, pts[0][1]]] as const : pts;
  const linePath = linePts.map(([x, y], i) => `${i === 0 ? 'M' : 'L'}${x.toFixed(2)},${y.toFixed(2)}`).join(' ');
  const areaPath = `${linePath} L${linePts[linePts.length - 1][0]},${height} L${linePts[0][0]},${height} Z`;
  return (
    <svg viewBox={`0 0 ${width} ${height}`} className="sparkline" preserveAspectRatio="none" aria-hidden="true">
      <defs>
        <linearGradient id={gid} x1="0" y1="0" x2="0" y2="1">
          <stop offset="0" stopColor={color} stopOpacity="0.28" />
          <stop offset="1" stopColor={color} stopOpacity="0" />
        </linearGradient>
      </defs>
      {fill && <path d={areaPath} fill={`url(#${gid})`} />}
      <path d={linePath} fill="none" stroke={color} strokeWidth={strokeWidth} strokeLinecap="round" strokeLinejoin="round" vectorEffect="non-scaling-stroke" />
      {n > 1 && <circle cx={pts[n - 1][0]} cy={pts[n - 1][1]} r="3" fill={color} stroke="var(--panel)" strokeWidth="1.5" vectorEffect="non-scaling-stroke" />}
    </svg>
  );
}

export function Bars({
  values,
  labels,
  color = 'var(--accent)',
  height = 90,
  format,
}: {
  values: number[];
  labels?: string[];
  color?: string;
  height?: number;
  format?: (v: number) => string;
}) {
  const max = Math.max(...values, 1);
  return (
    <div className="bars" style={{ height }}>
      {values.map((v, i) => (
        <div className="bar-col" key={i} title={`${labels?.[i] || ''} ${format ? format(v) : v}`}>
          <div className="bar-track">
            <div className="bar-fill" style={{ height: `${Math.max((v / max) * 100, 3)}%`, background: color }} />
          </div>
          {labels && <span className="bar-label">{labels[i]}</span>}
        </div>
      ))}
    </div>
  );
}
