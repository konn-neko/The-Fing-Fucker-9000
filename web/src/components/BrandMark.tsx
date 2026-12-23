import { useId } from 'react';

/** Lantern brand mark: a glowing hub with radio waves. */
export function BrandMark({ size = 34 }: { size?: number }) {
  const rawId = useId();
  const gid = `lg-${rawId.replace(/[^a-zA-Z0-9]/g, '')}`;
  return (
    <svg width={size} height={size} viewBox="0 0 64 64" aria-hidden="true" className="brand-mark">
      <defs>
        <linearGradient id={gid} x1="0" y1="0" x2="1" y2="1">
          <stop offset="0" stopColor="#14b8a6" />
          <stop offset="1" stopColor="#4f46e5" />
        </linearGradient>
      </defs>
      <rect width="64" height="64" rx="17" fill={`url(#${gid})`} />
      <circle cx="32" cy="32" r="6" fill="#fff" />
      <path d="M20 22a17 17 0 0 0 0 20M44 22a17 17 0 0 1 0 20" fill="none" stroke="#fff" strokeWidth="3.4" strokeLinecap="round" opacity=".86" />
      <path d="M13 15a26 26 0 0 0 0 34M51 15a26 26 0 0 1 0 34" fill="none" stroke="#fff" strokeWidth="3.4" strokeLinecap="round" opacity=".45" />
    </svg>
  );
}
