import { useState, type FormEvent } from 'react';
import { Eye, EyeOff, KeyRound, Lock, ShieldCheck, User } from 'lucide-react';
import type { BootstrapInfo } from '../types';
import { BrandMark } from './BrandMark';
import { Spinner } from './Common';

export function AuthScreen({ bootstrap, onDone }: { bootstrap: BootstrapInfo; onDone: () => Promise<void> | void }) {
  const isRelay = bootstrap.mode === 'relay';
  const setup = bootstrap.needs_setup;
  const [username, setUsername] = useState(setup ? 'admin' : '');
  const [password, setPassword] = useState('');
  const [confirm, setConfirm] = useState('');
  const [showPass, setShowPass] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    setError(null);
    if (!username.trim()) {
      setError('Enter your username.');
      return;
    }
    if (!password) {
      setError('Enter your password.');
      return;
    }
    if (setup) {
      if (password.length < 8) {
        setError('Use at least 8 characters for the password.');
        return;
      }
      if (password !== confirm) {
        setError('The two passwords do not match.');
        return;
      }
    }
    setBusy(true);
    try {
      const res = await fetch(setup ? '/api/auth/setup' : '/api/auth/login', {
        method: 'POST',
        credentials: 'same-origin',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ username: username.trim(), password }),
      });
      const payload = (await res.json().catch(() => null)) as { error?: string } | null;
      if (!res.ok) {
        setError(payload?.error || `Could not sign in (HTTP ${res.status}).`);
        setBusy(false);
        return;
      }
      await onDone();
    } catch {
      setError('Cannot reach the server. Check that it is running and try again.');
    }
    setBusy(false);
  };

  return (
    <div className="auth-page">
      <div className="auth-shell">
        <section className="auth-hero">
          <div className="auth-brand">
            <BrandMark size={40} />
            <span>
              <strong>Lantern</strong>
              <small>{isRelay ? 'Relay control plane' : 'Network agent'}</small>
            </span>
          </div>
          <div className="auth-hero-copy">
            <h1>{isRelay ? 'Every network. One calm place.' : 'See every device on your network.'}</h1>
            <p>
              {isRelay
                ? 'Your agents call home through encrypted outbound tunnels. Open any network from here — no port forwarding, no VPN.'
                : 'A friendly network scanner and monitor you run yourself. Discover devices, watch for changes, and diagnose trouble in a few clicks.'}
            </p>
            <ul className="auth-points">
              <li>
                <span><ShieldCheck size={17} /></span>
                <div>
                  <strong>{isRelay ? 'Outbound-only tunnels' : 'Private by design'}</strong>
                  <small>{isRelay ? 'Agents dial out to the relay over TLS.' : 'Runs on your hardware. Your data never leaves it.'}</small>
                </div>
              </li>
              <li>
                <span><KeyRound size={17} /></span>
                <div>
                  <strong>{isRelay ? 'Fleet-wide control' : 'Scan, watch, diagnose'}</strong>
                  <small>{isRelay ? 'Enroll an agent with one command, then open it anywhere.' : 'Scan types, alerts, tools, Wi-Fi and NAT insight.'}</small>
                </div>
              </li>
              <li>
                <span><Eye size={17} /></span>
                <div>
                  <strong>Made to fit you</strong>
                  <small>Themes, accent colors, density, feature flags and scan profiles.</small>
                </div>
              </li>
            </ul>
          </div>
          <div className="auth-orbit" aria-hidden="true">
            <span className="orbit-ring r1" />
            <span className="orbit-ring r2" />
            <span className="orbit-ring r3" />
            <span className="orbit-node n1" />
            <span className="orbit-node n2" />
            <span className="orbit-node n3" />
            <span className="orbit-core"><BrandMark size={44} /></span>
          </div>
          <div className="auth-hero-foot">Lantern {bootstrap.version}</div>
        </section>

        <section className="auth-panel">
          <div className="auth-card">
            <div className="auth-mobile-brand">
              <BrandMark size={32} />
              <strong>Lantern</strong>
            </div>
            <div className="auth-kicker">{isRelay ? 'Relay portal' : 'Self-hosted agent'}</div>
            <h2>{setup ? (isRelay ? 'Create the relay administrator' : 'Create your admin account') : 'Welcome back'}</h2>
            <p className="auth-sub">
              {setup
                ? 'This is the first run. Pick a username and password. Everything is stored locally on this machine.'
                : `Sign in to manage ${isRelay ? 'your agents' : 'your network'}.`}
            </p>
            <form onSubmit={submit} className="auth-form" noValidate>
              <div className="field">
                <label className="field-label" htmlFor="auth-username">Username</label>
                <div className="input-wrap">
                  <User size={16} className="input-leading" />
                  <input
                    id="auth-username"
                    className="input has-leading"
                    autoComplete="username"
                    autoCapitalize="none"
                    spellCheck={false}
                    value={username}
                    onChange={(e) => setUsername(e.target.value)}
                    placeholder="admin"
                    autoFocus
                  />
                </div>
              </div>
              <div className="field">
                <label className="field-label" htmlFor="auth-password">Password</label>
                <div className="input-wrap">
                  <Lock size={16} className="input-leading" />
                  <input
                    id="auth-password"
                    className="input has-leading has-trailing"
                    type={showPass ? 'text' : 'password'}
                    autoComplete={setup ? 'new-password' : 'current-password'}
                    value={password}
                    onChange={(e) => setPassword(e.target.value)}
                    placeholder={setup ? 'At least 8 characters' : 'Your password'}
                  />
                  <button
                    type="button"
                    className="input-icon-btn"
                    onClick={() => setShowPass((v) => !v)}
                    aria-label={showPass ? 'Hide password' : 'Show password'}
                    title={showPass ? 'Hide password' : 'Show password'}
                  >
                    {showPass ? <EyeOff size={16} /> : <Eye size={16} />}
                  </button>
                </div>
              </div>
              {setup && (
                <div className="field">
                  <label className="field-label" htmlFor="auth-confirm">Confirm password</label>
                  <div className="input-wrap">
                    <Lock size={16} className="input-leading" />
                    <input
                      id="auth-confirm"
                      className="input has-leading"
                      type={showPass ? 'text' : 'password'}
                      autoComplete="new-password"
                      value={confirm}
                      onChange={(e) => setConfirm(e.target.value)}
                      placeholder="Repeat the password"
                    />
                  </div>
                </div>
              )}
              {error && (
                <div className="auth-error" role="alert">
                  {error}
                </div>
              )}
              <button type="submit" className="btn btn-primary btn-lg auth-submit" disabled={busy}>
                {busy && <Spinner size={16} />}
                {setup ? 'Create account & continue' : 'Sign in'}
              </button>
            </form>
            <div className="auth-foot">
              {isRelay
                ? 'Deploy agents on Linux, Windows, Android, or in Docker.'
                : 'Tip: run Lantern on a small always-on box to monitor your network 24/7.'}
            </div>
          </div>
        </section>
      </div>
    </div>
  );
}
