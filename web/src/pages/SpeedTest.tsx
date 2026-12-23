import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { ArrowDown, ArrowUp, Clock, Gauge, Play, Server, TriangleAlert } from 'lucide-react';
import { useApp, useLiveRefresh } from '../context';
import type { SpeedTestResult, ToolResult } from '../types';
import { errorMessage } from '../api';
import { formatBytes, formatDateTime, formatMbps, formatRelative } from '../utils';
import { EmptyState, ErrorBox, FeatureOff, PageHeader, Skeleton, Spinner } from '../components/Common';
import { Gauge as GaugeChart, Sparkline } from '../components/Charts';

const STAGES = [
  'Measuring latency…',
  'Testing download speed…',
  'Testing download speed…',
  'Testing upload speed…',
  'Finishing up…',
];

function gaugeMax(...values: number[]): number {
  const top = Math.max(...values, 10);
  const padded = top * 1.15;
  const steps = [25, 50, 100, 250, 500, 1000, 2500, 5000, 10000];
  for (const s of steps) {
    if (padded <= s) return s;
  }
  return Math.ceil(padded / 1000) * 1000;
}

export function SpeedTestPage() {
  const { api, features, toast } = useApp();
  const [history, setHistory] = useState<SpeedTestResult[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [running, setRunning] = useState(false);
  const [runError, setRunError] = useState<string | null>(null);
  const [duration, setDuration] = useState('8');
  const [stage, setStage] = useState(0);
  const [elapsedMs, setElapsedMs] = useState(0);
  const loadedOnce = useRef(false);

  const load = useCallback(
    async (initial = false) => {
      if (!features.speedtest) {
        setLoading(false);
        return;
      }
      if (initial) setLoading(true);
      try {
        const list = await api<SpeedTestResult[]>('/speedtests');
        setHistory(list);
        setError(null);
        loadedOnce.current = true;
      } catch (err) {
        if (!loadedOnce.current) setError(errorMessage(err));
      } finally {
        if (initial) setLoading(false);
      }
    },
    [api, features.speedtest],
  );

  useEffect(() => {
    void load(true);
  }, [load]);

  useLiveRefresh(() => void load(false), features.speedtest);

  useEffect(() => {
    if (!running) return;
    const started = Date.now();
    setElapsedMs(0);
    setStage(0);
    const expected = (Number(duration) || 8) * 2600;
    const tick = window.setInterval(() => {
      const e = Date.now() - started;
      setElapsedMs(e);
      const p = Math.min(e / expected, 0.97);
      setStage(p < 0.12 ? 0 : p < 0.25 ? 1 : p < 0.6 ? 2 : p < 0.92 ? 3 : 4);
    }, 200);
    return () => window.clearInterval(tick);
  }, [running, duration]);

  const start = async () => {
    setRunning(true);
    setRunError(null);
    try {
      const res = await api<ToolResult<SpeedTestResult>>('/tools/speedtest', {
        method: 'POST',
        json: { duration_secs: Number(duration) || 8 },
      });
      if (res.ok && res.data) {
        const r = res.data;
        toast(`Speed test complete: ${formatMbps(r.download_mbps)} down, ${formatMbps(r.upload_mbps)} up`, 'success');
        await load(false);
      } else {
        setRunError(res.summary || 'The speed test failed.');
      }
    } catch (err) {
      setRunError(errorMessage(err));
    } finally {
      setRunning(false);
    }
  };

  const latest = history[0] || null;
  const maxScale = useMemo(
    () => gaugeMax(...history.slice(0, 12).flatMap((h) => [h.download_mbps, h.upload_mbps])),
    [history],
  );
  const chrono = useMemo(() => [...history].reverse(), [history]);
  const downSpark = chrono.slice(-14).map((h) => h.download_mbps);
  const upSpark = chrono.slice(-14).map((h) => h.upload_mbps);

  if (!features.speedtest) {
    return (
      <div className="page">
        <PageHeader title="Speed test" subtitle="Measure what your internet connection can do." />
        <FeatureOff title="Speed test is turned off" message="Enable the “Speed test” feature flag to measure download, upload, ping and jitter from the agent." />
      </div>
    );
  }

  return (
    <div className="page speed-page">
      <PageHeader
        title="Speed test"
        subtitle="Measure download, upload, latency and jitter from the agent’s point of view."
      />

      <section className="card speed-hero">
        <div className="speed-hero-copy">
          <div className="speed-hero-icon"><Gauge size={22} /></div>
          <h2>{running ? 'Testing your connection' : 'How fast is this line?'}</h2>
          <p>
            The agent measures latency and jitter, then downloads and uploads data through Cloudflare’s speed test service. Results are saved to your history.
          </p>
          <div className="speed-controls">
            <label className="speed-duration" htmlFor="speed-duration">
              <span>Test length</span>
              <select id="speed-duration" className="select" value={duration} onChange={(e) => setDuration(e.target.value)} disabled={running}>
                <option value="5">Quick · 5 s</option>
                <option value="8">Standard · 8 s</option>
                <option value="12">Thorough · 12 s</option>
              </select>
            </label>
            <button type="button" className="btn btn-primary btn-lg" onClick={() => void start()} disabled={running}>
              {running ? <Spinner size={17} /> : <Play size={17} />} {running ? 'Testing…' : latest ? 'Test again' : 'Start speed test'}
            </button>
          </div>
          <p className="speed-data-note">
            <TriangleAlert size={14} /> This uses real data (tens to hundreds of megabytes, depending on speed and length). The exchange rate counts toward any data cap.
          </p>
          {runError && <div className="form-error">{runError}</div>}
        </div>

        <div className="speed-hero-gauges">
          {running ? (
            <div className="speed-running">
              <div className="speed-radar" aria-hidden="true">
                <span className="speed-radar-ring r1" />
                <span className="speed-radar-ring r2" />
                <span className="speed-radar-ring r3" />
                <span className="speed-radar-core"><Gauge size={26} /></span>
              </div>
              <strong>{STAGES[stage]}</strong>
              <span className="mono speed-elapsed">{(elapsedMs / 1000).toFixed(1)}s elapsed</span>
              <div className="speed-steps">
                {['Ping', 'Download', 'Upload'].map((label, i) => {
                  const activeIdx = stage === 0 ? 0 : stage <= 2 ? 1 : 2;
                  return (
                    <span key={label} className={`speed-step${i < activeIdx ? ' is-done' : i === activeIdx ? ' is-active' : ''}`}>
                      {label}
                    </span>
                  );
                })}
              </div>
            </div>
          ) : (
            <>
              <GaugeChart
                value={latest?.download_mbps || 0}
                max={maxScale}
                display={latest ? (latest.download_mbps >= 100 ? latest.download_mbps.toFixed(0) : latest.download_mbps.toFixed(1)) : '—'}
                unit="Mbps"
                label="Download"
                color="#0d9488"
                sub={<><ArrowDown size={12} /> from the internet</>}
              />
              <GaugeChart
                value={latest?.upload_mbps || 0}
                max={maxScale}
                display={latest ? (latest.upload_mbps >= 100 ? latest.upload_mbps.toFixed(0) : latest.upload_mbps.toFixed(1)) : '—'}
                unit="Mbps"
                label="Upload"
                color="#5b5bd6"
              />
            </>
          )}
        </div>
      </section>

      {latest && !running && (
        <div className="speed-facts">
          <div className="card speed-fact">
            <span className="speed-fact-icon"><Clock size={18} /></span>
            <div>
              <small>Ping</small>
              <strong>{Math.round(latest.ping_ms)} ms</strong>
            </div>
          </div>
          <div className="card speed-fact">
            <span className="speed-fact-icon"><ArrowUp size={18} /></span>
            <div>
              <small>Jitter</small>
              <strong>{latest.jitter_ms.toFixed(1)} ms</strong>
            </div>
          </div>
          <div className="card speed-fact">
            <span className="speed-fact-icon"><ArrowDown size={18} /></span>
            <div>
              <small>Data used</small>
              <strong>{formatBytes(latest.bytes_downloaded + latest.bytes_uploaded)}</strong>
            </div>
          </div>
          <div className="card speed-fact wide">
            <span className="speed-fact-icon"><Server size={18} /></span>
            <div>
              <small>Server &amp; time</small>
              <strong>{latest.server} · {formatRelative(latest.created_at)}</strong>
            </div>
          </div>
        </div>
      )}

      <div className="speed-lower">
        <section className="card speed-chart-card">
          <div className="card-head compact">
            <div>
              <h2>Trend</h2>
              <p>Download and upload across your recent tests.</p>
            </div>
          </div>
          {history.length === 0 ? (
            <EmptyState icon={<Gauge size={24} />} title="No history yet" text="Run a speed test to start a trend line." />
          ) : (
            <div className="speed-trends">
              <div className="speed-trend">
                <div className="speed-trend-head">
                  <span><i className="legend-dot legend-download" /> Download</span>
                  <strong>{formatMbps(latest?.download_mbps || 0)}</strong>
                </div>
                <Sparkline values={downSpark} color="#0d9488" height={78} width={320} />
              </div>
              <div className="speed-trend">
                <div className="speed-trend-head">
                  <span><i className="legend-dot legend-upload" /> Upload</span>
                  <strong>{formatMbps(latest?.upload_mbps || 0)}</strong>
                </div>
                <Sparkline values={upSpark} color="#5b5bd6" height={78} width={320} />
              </div>
            </div>
          )}
        </section>

        <section className="card speed-history-card">
          <div className="card-head compact">
            <div>
              <h2>History</h2>
              <p>The last {history.length || 0} test{history.length === 1 ? '' : 's'}.</p>
            </div>
          </div>
          {loading && history.length === 0 ? (
            <div className="speed-skel">
              <Skeleton height={38} radius={10} />
              <Skeleton height={38} radius={10} />
              <Skeleton height={38} radius={10} />
            </div>
          ) : error && history.length === 0 ? (
            <ErrorBox message={error} onRetry={() => void load(true)} />
          ) : history.length === 0 ? (
            <div className="mini-empty">Completed tests will be listed here.</div>
          ) : (
            <div className="table-scroll">
              <table className="data-table compact">
                <thead>
                  <tr>
                    <th>When</th>
                    <th>Down</th>
                    <th>Up</th>
                    <th>Ping</th>
                  </tr>
                </thead>
                <tbody>
                  {history.slice(0, 12).map((h) => (
                    <tr key={h.id}>
                      <td title={formatDateTime(h.created_at)}>{formatRelative(h.created_at)}</td>
                      <td className="mono">{formatMbps(h.download_mbps)}</td>
                      <td className="mono">{formatMbps(h.upload_mbps)}</td>
                      <td className="mono">{Math.round(h.ping_ms)} ms</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
        </section>
      </div>
    </div>
  );
}
