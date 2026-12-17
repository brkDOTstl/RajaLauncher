import React, { useEffect, useState } from "react";
import { ChevronDown, ChevronRight } from "lucide-react";

/** Slanted note lanes echo the independent platter mark on the launch screen. */
export const BrandMark: React.FC<{ size?: number }> = ({ size = 34 }) => (
  <svg aria-hidden="true" width={size} height={size} viewBox="0 0 36 36" fill="none" className="shrink-0">
    <rect width="36" height="36" rx="5" fill="var(--accent)"/>
    <g transform="translate(18 18) skewX(-12) translate(-18 -18)" fill="var(--brand-ink)">
      <rect x="7" y="15" width="3.5" height="10" rx=".75"/>
      <rect x="13" y="9" width="3.5" height="18" rx=".75"/>
      <rect x="19" y="13" width="3.5" height="14" rx=".75"/>
      <rect x="25" y="9" width="3.5" height="10" rx=".75"/>
    </g>
  </svg>
);

export const PageHeader: React.FC<{
  title: string;
  subtitle?: string;
  actions?: React.ReactNode;
}> = ({ title, subtitle, actions }) => (
  <div className="desk-page-header flex flex-wrap items-start justify-between gap-4 pb-1">
    <div className="min-w-0">
      <h1 className="text-[20px] font-semibold tracking-[-0.015em] text-[var(--text-primary)] leading-snug">
        {title}
      </h1>
      {subtitle && (
        <p className="text-[13px] text-[var(--text-secondary)] mt-0.5 leading-relaxed">
          {subtitle}
        </p>
      )}
    </div>
    {actions && <div className="flex items-center gap-2 shrink-0">{actions}</div>}
  </div>
);

export const SectionTitle: React.FC<{
  children: React.ReactNode;
  right?: React.ReactNode;
}> = ({ children, right }) => (
  <div className="desk-section-title flex items-center justify-between gap-2 mb-2">
    <h2 className="text-[12px] font-semibold uppercase tracking-[0.04em] text-[var(--text-tertiary)]">
      {children}
    </h2>
    {right}
  </div>
);

/** WinUI 3 Fluent 2 style ToggleSwitch */
export const ToggleSwitch: React.FC<{
  checked: boolean;
  onChange: (checked: boolean) => void;
  disabled?: boolean;
  label?: string;
}> = ({ checked, onChange, disabled, label }) => (
  <button
    type="button"
    role="switch"
    aria-checked={checked}
    aria-label={label}
    disabled={disabled}
    onClick={() => onChange(!checked)}
    className={`desk-toggle relative inline-flex h-[20px] w-[38px] shrink-0 items-center rounded-full border transition-colors duration-150 disabled:opacity-40 ${
      checked
        ? "bg-[var(--accent)] border-transparent"
        : "bg-[var(--bg-control)] border-[var(--border-strong)] hover:bg-[var(--bg-surface-hover)]"
    }`}
  >
    <span
      className={`inline-block h-[12px] w-[12px] rounded-full transition-transform duration-150 ${
        checked
          ? "translate-x-[20px] bg-white dark:bg-[#0b1623] shadow-xs"
          : "translate-x-[3px] bg-[var(--text-secondary)]"
      }`}
    />
  </button>
);

export type BadgeTone = "neutral" | "accent" | "success" | "warn" | "danger";

const TONE_CLASS: Record<BadgeTone, string> = {
  neutral:
    "bg-[var(--bg-surface-subtle)] text-[var(--text-secondary)] border-[var(--border-subtle)]",
  accent:
    "bg-[var(--accent-soft)] text-[var(--accent-text)] border-[var(--accent-border)]",
  success:
    "bg-[var(--success-bg)] text-[var(--success-text)] border-[var(--success-border)]",
  warn: "bg-[var(--warn-bg)] text-[var(--warn-text)] border-[var(--warn-border)]",
  danger:
    "bg-[var(--danger-bg)] text-[var(--danger-text)] border-[var(--danger-border)]",
};

export const Badge: React.FC<{
  tone?: BadgeTone;
  children: React.ReactNode;
  className?: string;
  title?: string;
}> = ({ tone = "neutral", children, className = "", title }) => (
  <span
    title={title}
    className={`inline-flex items-center gap-1 px-2 py-0.5 rounded-[5px] border text-[11px] font-medium leading-4 ${TONE_CLASS[tone]} ${className}`}
  >
    {children}
  </span>
);

/** WinUI 3 SettingsCard: crisp single-row horizontal preference container */
export const SettingsRow: React.FC<{
  icon?: React.ReactNode;
  title: React.ReactNode;
  description?: React.ReactNode;
  control: React.ReactNode;
  className?: string;
}> = ({ icon, title, description, control, className = "" }) => (
  <div
    className={`setting-row surface-card px-4 py-3 flex items-center justify-between gap-4 ${className}`}
  >
    <div className="flex items-center gap-3 min-w-0">
      {icon && (
        <div className="w-8 h-8 rounded-lg bg-[var(--bg-surface-subtle)] border border-[var(--border-subtle)] text-[var(--text-secondary)] flex items-center justify-center shrink-0">
          {icon}
        </div>
      )}
      <div className="min-w-0">
        <div className="text-[13px] font-medium text-[var(--text-primary)] leading-snug">
          {title}
        </div>
        {description && (
          <div className="text-[12px] text-[var(--text-secondary)] mt-0.5 leading-snug">
            {description}
          </div>
        )}
      </div>
    </div>
    <div className="shrink-0 flex items-center gap-2">{control}</div>
  </div>
);

/** WinUI 3 SettingsExpander: collapsible disclosure panel */
export const ExpanderCard: React.FC<{
  icon?: React.ReactNode;
  title: React.ReactNode;
  subtitle?: React.ReactNode;
  right?: React.ReactNode;
  open: boolean;
  onToggle: () => void;
  children: React.ReactNode;
}> = ({ icon, title, subtitle, right, open, onToggle, children }) => {
  const titleId = React.useId();
  return (
    <div className="surface-card desk-expander overflow-hidden">
      <div className="px-4 py-3 flex items-center justify-between gap-3 hover:bg-[var(--bg-surface-subtle)]/60 transition-colors">
        <button
          type="button"
          aria-expanded={open}
          onClick={onToggle}
          className="flex-1 flex items-center gap-3 min-w-0 text-left"
        >
          {icon && (
            <div className="w-8 h-8 rounded-lg bg-[var(--bg-surface-subtle)] border border-[var(--border-subtle)] text-[var(--text-secondary)] flex items-center justify-center shrink-0">
              {icon}
            </div>
          )}
          <div className="min-w-0">
            <div id={titleId} className="text-[13px] font-medium text-[var(--text-primary)] flex items-center gap-2 flex-wrap">
              {title}
            </div>
            {subtitle && (
              <div className="text-[12px] text-[var(--text-tertiary)] truncate mt-0.5">
                {subtitle}
              </div>
            )}
          </div>
        </button>
        <div className="flex items-center gap-2 shrink-0">
          {right}
          <button
            type="button"
            aria-expanded={open}
            onClick={onToggle}
            aria-labelledby={titleId}
            className="p-1.5 rounded-md text-[var(--text-tertiary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-surface-hover)] transition"
          >
            {open ? <ChevronDown className="w-4 h-4" /> : <ChevronRight className="w-4 h-4" />}
          </button>
        </div>
      </div>
      {open && (
        <div className="border-t border-[var(--border-subtle)] bg-[var(--bg-surface-subtle)]/55 px-4 py-3.5">
          {children}
        </div>
      )}
    </div>
  );
};

/**
 * Signed integer input that allows freely typing "-", clearing the box, and using Up/Down arrows
 * without fighting React controlled state when entering negative numbers.
 */
export const SignedIntInput: React.FC<{
  value: number;
  onChange: (val: number) => void;
  onFocus?: () => void;
  min?: number;
  max?: number;
  disabled?: boolean;
  className?: string;
}> = ({ value, onChange, onFocus, min, max, disabled, className = "" }) => {
  const [draft, setDraft] = useState(String(value));
  const [focused, setFocused] = useState(false);

  useEffect(() => {
    if (disabled && focused) {
      setFocused(false);
    }
    if (!focused || disabled) {
      setDraft(String(value));
    }
  }, [value, focused, disabled]);

  const clampVal = (n: number) => {
    let r = Math.round(n);
    if (min !== undefined && r < min) r = min;
    if (max !== undefined && r > max) r = max;
    return r;
  };

  const handleChange = (e: React.ChangeEvent<HTMLInputElement>) => {
    if (disabled) return;
    const raw = e.target.value;
    // Allow empty string, lone "-", or optional leading "-" followed by digits
    if (!/^-?\d*$/.test(raw)) return;
    setDraft(raw);
    if (raw !== "" && raw !== "-") {
      const parsed = parseInt(raw, 10);
      if (Number.isFinite(parsed)) {
        onChange(clampVal(parsed));
      }
    }
  };

  const handleBlur = () => {
    setFocused(false);
    if (draft === "" || draft === "-") {
      const fallback = draft === "" ? clampVal(0) : value;
      onChange(fallback);
      setDraft(String(fallback));
    } else {
      const parsed = clampVal(parseInt(draft, 10));
      onChange(parsed);
      setDraft(String(parsed));
    }
  };

  const handleKeyDown = (e: React.KeyboardEvent<HTMLInputElement>) => {
    if (disabled) return;
    if (e.key === "ArrowUp" || e.key === "ArrowDown") {
      e.preventDefault();
      const step = e.shiftKey ? 10 : 1;
      const next = clampVal(value + (e.key === "ArrowUp" ? step : -step));
      onChange(next);
      setDraft(String(next));
    } else if (e.key === "Enter") {
      (e.currentTarget as HTMLInputElement).blur();
    }
  };

  return (
    <input
      type="text"
      inputMode="numeric"
      value={draft}
      disabled={disabled}
      onFocus={() => {
        setFocused(true);
        onFocus?.();
      }}
      onBlur={handleBlur}
      onChange={handleChange}
      onKeyDown={handleKeyDown}
      className={className}
    />
  );
};
