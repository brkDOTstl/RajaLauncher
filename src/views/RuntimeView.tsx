import React from "react";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { openPath } from "@tauri-apps/plugin-opener";
import {
  ShieldCheck,
  Database,
  Eraser,
  FolderOpen,
  Trash2,
  CheckCircle2,
  AlertTriangle,
  XCircle,
  Volume2,
  Keyboard,
  Activity,
} from "lucide-react";
import { api } from "../api";
import {
  Badge,
  PageHeader,
  SectionTitle,
  SettingsRow,
  ToggleSwitch,
} from "../components/ui";
import type { Translations } from "../i18n";
import {
  applyGcPresetToExtraArgs,
  getPerfFlagOverrides,
  hasExplicitGcCollectorFlag,
  normalizeGcPreset,
  normalizeWasapiMode,
  type GameInstance,
  type GameScanResult,
  type WasapiMode,
} from "../types";

interface Props {
  t: Translations;
  instance: GameInstance;
  scan: GameScanResult | null;
  activePlayerId: string;
  onUpdateInstance: (next: GameInstance) => Promise<void>;
  onRemoveInstance: () => Promise<void>;
  onRescan: () => Promise<void>;
  notify: (msg: string, isError?: boolean) => void;
}

export const RuntimeView: React.FC<Props> = ({
  t,
  instance,
  scan,
  activePlayerId,
  onUpdateInstance,
  onRemoveInstance,
  onRescan,
  notify,
}) => {
  const wasapiMode = normalizeWasapiMode(instance.wasapiMode);
  const gcPreset = normalizeGcPreset(instance.gcPreset);
  const hasManualGcFlag = hasExplicitGcCollectorFlag(instance);
  const [zgcProbeState, setZgcProbeState] = React.useState<
    "idle" | "checking" | "supported" | "unsupported"
  >("idle");
  React.useEffect(() => {
    if (gcPreset !== "zgc") {
      setZgcProbeState("idle");
      return;
    }
    let cancelled = false;
    setZgcProbeState("checking");
    api
      .probeInstanceZgcSupport(
        instance.gameDir,
        instance.runtimeMode,
        instance.customJavaPath,
        instance.selectedCoreJar ?? null
      )
      .then((res) => {
        if (!cancelled) {
          setZgcProbeState(res.supported ? "supported" : "unsupported");
        }
      })
      .catch(() => {
        if (!cancelled) {
          setZgcProbeState("unsupported");
        }
      });
    return () => {
      cancelled = true;
    };
  }, [
    gcPreset,
    instance.gameDir,
    instance.runtimeMode,
    instance.customJavaPath,
    instance.selectedCoreJar,
  ]);
  const windowsRawKeyboard = Boolean(instance.windowsRawKeyboard);
  const audioDiagnostics = Boolean(instance.audioDiagnostics);
  const perfOverrides = getPerfFlagOverrides(instance);

  const sourceLabel = (src: string) => {
    switch (src) {
      case "bundled":
        return t.runtime.sourceBundled;
      case "game_jre":
        return t.runtime.sourceGameJre;
      case "custom":
        return t.runtime.sourceCustom;
      default:
        return t.runtime.sourceSystem;
    }
  };

  const pickCustomJava = async () => {
    const selected = await openDialog({
      multiple: false,
      filters: [{ name: "Java Executable", extensions: ["exe"] }],
    });
    if (typeof selected === "string") {
      await onUpdateInstance({
        ...instance,
        runtimeMode: "custom",
        customJavaPath: selected,
      });
      await onRescan();
    }
  };

  const backupScores = async () => {
    if (!activePlayerId) return;
    try {
      const res = await api.backupScoreDb(instance.gameDir, activePlayerId);
      notify(`${res.message}${res.detail ? ` → ${res.detail}` : ""}`);
    } catch (e) {
      notify(String(e), true);
    }
  };

  const cleanLocks = async () => {
    try {
      const res = await api.cleanLockFiles(instance.gameDir);
      notify(`${res.message}${res.detail ? ` (${res.detail})` : ""}`);
    } catch (e) {
      notify(String(e), true);
    }
  };

  const openSubDir = async (sub?: string) => {
    try {
      const full = sub ? `${instance.gameDir}\\${sub}` : instance.gameDir;
      await openPath(full);
    } catch (e) {
      notify(String(e), true);
    }
  };

  return (
    <div className="h-full overflow-y-auto">
      <div className="max-w-[920px] mx-auto px-6 py-5 space-y-6">
        <PageHeader title={t.runtime.title} subtitle={t.runtime.subtitle} />

        {/* Java Runtime Selection */}
        <section>
          <SectionTitle
            right={
              <button
                onClick={pickCustomJava}
                className="fluent-btn-secondary h-7 px-2.5 rounded-[6px] text-[12px] font-medium"
              >
                {t.runtime.browseJava}
              </button>
            }
          >
            {t.runtime.javaSection}
          </SectionTitle>

          <div className="grid grid-cols-1 md:grid-cols-2 gap-2.5">
            {(scan?.runtimes || []).map((rt) => {
              const selected = instance.runtimeMode === rt.source;
              return (
                <button
                  key={rt.source + rt.homeDir}
                  onClick={() =>
                    onUpdateInstance({
                      ...instance,
                      runtimeMode: rt.source,
                    })
                  }
                  className={`relative text-left p-3.5 rounded-[10px] border transition ${
                    selected
                      ? "bg-[var(--accent-soft)]/35 border-[var(--accent)] shadow-[0_1px_3px_rgba(0,103,192,0.1)]"
                      : "bg-[var(--bg-surface)] border-[var(--border-subtle)] hover:border-[var(--border-strong)] shadow-[0_1px_2px_rgba(15,23,42,0.03)]"
                  }`}
                >
                  {selected && (
                    <span className="absolute left-0 top-3 bottom-3 w-[3px] rounded-r-full bg-[var(--accent)]" />
                  )}
                  <div className="flex items-center justify-between gap-2 mb-1">
                    <span className="text-[13px] font-semibold text-[var(--text-primary)]">
                      {sourceLabel(rt.source)}
                    </span>
                    {rt.exists ? (
                      rt.hasJavafx ? (
                        <Badge tone="success">
                          <CheckCircle2 className="w-3 h-3" />
                          {t.runtime.javafxOk}
                        </Badge>
                      ) : (
                        <Badge tone="warn">
                          <AlertTriangle className="w-3 h-3" />
                          {t.runtime.javafxMissing}
                        </Badge>
                      )
                    ) : (
                      <Badge tone="neutral">
                        <XCircle className="w-3 h-3" />
                        {t.runtime.notFound}
                      </Badge>
                    )}
                  </div>
                  <div className="text-[12px] text-[var(--text-secondary)]">
                    {rt.exists
                      ? `Java ${rt.version}${rt.implementor ? ` · ${rt.implementor}` : ""}`
                      : "—"}
                  </div>
                  <div className="text-[11px] font-mono text-[var(--text-tertiary)] truncate mt-1">
                    {rt.homeDir}
                  </div>
                </button>
              );
            })}
          </div>
        </section>

        {/* JVM & Process Settings */}
        <section className="space-y-2">
          <SectionTitle>{t.runtime.jvmSection}</SectionTitle>
          <SettingsRow
            title={t.runtime.maxMem}
            description={`${instance.jvmMaxMemMb} MB`}
            control={
              <div className="flex items-center gap-3 w-56">
                <input
                  type="range"
                  min={1024}
                  max={8192}
                  step={256}
                  value={instance.jvmMaxMemMb}
                  onChange={(e) =>
                    onUpdateInstance({
                      ...instance,
                      jvmMaxMemMb: Number(e.target.value),
                    })
                  }
                  className="flex-1 accent-[var(--accent)]"
                />
                <span className="text-[12px] font-mono font-semibold text-[var(--accent-text)] tabular-nums w-16 text-right">
                  {instance.jvmMaxMemMb}M
                </span>
              </div>
            }
          />
          <SettingsRow
            title={t.runtime.priority}
            control={
              <select
                value={instance.processPriority}
                onChange={(e) =>
                  onUpdateInstance({
                    ...instance,
                    processPriority: e.target.value as GameInstance["processPriority"],
                  })
                }
                className="fluent-input h-8 px-2.5 text-[12px] w-60"
              >
                <option value="normal">{t.runtime.prioNormal}</option>
                <option value="above_normal">{t.runtime.prioAbove}</option>
                <option value="high">{t.runtime.prioHigh}</option>
              </select>
            }
          />
          <SettingsRow
            title={
              <span className="flex items-center gap-2 flex-wrap">
                <span>{t.runtime.gcPreset}</span>
                {gcPreset === "zgc" && zgcProbeState === "checking" ? (
                  <Badge tone="neutral">{t.runtime.zgcChecking}</Badge>
                ) : gcPreset === "zgc" && zgcProbeState === "unsupported" ? (
                  <Badge tone="warn">{t.runtime.zgcUnsupported}</Badge>
                ) : gcPreset === "zgc" && zgcProbeState === "supported" ? (
                  <Badge tone="accent" className="font-mono text-[10px]">
                    -XX:+UseZGC
                  </Badge>
                ) : gcPreset === "auto-zgc" && hasManualGcFlag ? (
                  <Badge tone="neutral">{t.runtime.autoZgcManualOverride}</Badge>
                ) : gcPreset === "g1-lowpause" ? (
                  <Badge tone="accent" className="font-mono text-[10px]">
                    G1GC · 10ms
                  </Badge>
                ) : null}
              </span>
            }
            control={
              <select
                value={gcPreset}
                aria-label={t.runtime.gcPreset}
                onChange={(e) => {
                  const next = normalizeGcPreset(e.target.value);
                  if (next === gcPreset) return;
                  onUpdateInstance({
                    ...instance,
                    gcPreset: next,
                    jvmExtraArgs: applyGcPresetToExtraArgs(instance.jvmExtraArgs || "", next),
                  });
                }}
                className="fluent-input h-8 px-2.5 text-[12px] w-72"
              >
                <option value="default">{t.runtime.gcDefault}</option>
                <option value="auto-zgc">{t.runtime.gcAutoZgc}</option>
                <option value="zgc">{t.runtime.gcZgc}</option>
                <option value="g1-lowpause">{t.runtime.gcG1LowPause}</option>
              </select>
            }
          />
          <SettingsRow
            title={t.runtime.extraJvmArgs}
            control={
              <input
                value={instance.jvmExtraArgs}
                onChange={(e) =>
                  onUpdateInstance({ ...instance, jvmExtraArgs: e.target.value })
                }
                placeholder="-XX:+UseG1GC"
                className="fluent-input h-8 px-2.5 text-[12px] font-mono w-72"
              />
            }
          />
          <SettingsRow
            icon={<ShieldCheck className="w-4 h-4 text-[var(--accent)]" />}
            title={t.runtime.configGuard}
            description={t.runtime.configGuardDetail}
            control={
              <ToggleSwitch
                checked={instance.protectConfig}
                onChange={(v) =>
                  onUpdateInstance({ ...instance, protectConfig: v })
                }
              />
            }
          />
        </section>

        {/* beatoraja-perf Performance & Low-Latency Overrides */}
        <section className="space-y-2">
          <div>
            <SectionTitle>{t.runtime.perfSection}</SectionTitle>
            <p className="text-[12px] text-[var(--text-secondary)] -mt-1 mb-1">
              {t.runtime.perfSubtitle}
            </p>
          </div>

          <SettingsRow
            icon={<Volume2 className="w-4 h-4 text-[var(--accent)]" />}
            title={
              <span className="flex items-center gap-2 flex-wrap">
                <span>{t.runtime.wasapiMode}</span>
                {perfOverrides.wasapiMode ? (
                  <Badge tone="warn" title={perfOverrides.wasapiMode}>
                    {t.runtime.overriddenByCustomJvm}
                  </Badge>
                ) : (
                  wasapiMode !== "off" && (
                    <Badge tone={wasapiMode === "exclusive" ? "warn" : "accent"} className="font-mono text-[10px]">
                      -Dbeatoraja.wasapiMode={wasapiMode}
                    </Badge>
                  )
                )}
              </span>
            }
            description={
              <div className="space-y-1">
                <div>{t.runtime.wasapiModeDetail}</div>
                {wasapiMode === "exclusive" && !perfOverrides.wasapiMode && (
                  <div className="text-[var(--warn-text)] font-medium flex items-center gap-1">
                    <AlertTriangle className="w-3.5 h-3.5 shrink-0" />
                    <span>{t.runtime.wasapiExclusiveNote}</span>
                  </div>
                )}
              </div>
            }
            control={
              <select
                value={wasapiMode}
                onChange={(e) => {
                  const next = e.target.value as WasapiMode;
                  if (next === wasapiMode) return;
                  onUpdateInstance({ ...instance, wasapiMode: next });
                }}
                aria-label={t.runtime.wasapiMode}
                className="fluent-input h-8 px-2.5 text-[12px] w-72"
              >
                <option value="off">{t.runtime.wasapiOff}</option>
                <option value="shared-lowlatency">{t.runtime.wasapiShared}</option>
                <option value="exclusive">{t.runtime.wasapiExclusive}</option>
              </select>
            }
          />

          <SettingsRow
            icon={<Keyboard className="w-4 h-4 text-[var(--accent)]" />}
            title={
              <span className="flex items-center gap-2 flex-wrap">
                <span>{t.runtime.windowsRawKeyboard}</span>
                {perfOverrides.windowsRawKeyboard ? (
                  <Badge tone="warn" title={perfOverrides.windowsRawKeyboard}>
                    {t.runtime.overriddenByCustomJvm}
                  </Badge>
                ) : (
                  windowsRawKeyboard && (
                    <Badge tone="accent" className="font-mono text-[10px]">
                      -Dbeatoraja.windowsRawKeyboard=true
                    </Badge>
                  )
                )}
              </span>
            }
            description={t.runtime.windowsRawKeyboardDetail}
            control={
              <ToggleSwitch
                checked={windowsRawKeyboard}
                onChange={(v) =>
                  onUpdateInstance({ ...instance, windowsRawKeyboard: v })
                }
                label={t.runtime.windowsRawKeyboard}
              />
            }
          />

          <SettingsRow
            icon={<Activity className="w-4 h-4 text-[var(--accent)]" />}
            title={
              <span className="flex items-center gap-2 flex-wrap">
                <span>{t.runtime.audioDiagnostics}</span>
                {perfOverrides.audioDiagnostics ? (
                  <Badge tone="warn" title={perfOverrides.audioDiagnostics}>
                    {t.runtime.overriddenByCustomJvm}
                  </Badge>
                ) : (
                  audioDiagnostics && (
                    <Badge tone="accent" className="font-mono text-[10px]">
                      -Dbeatoraja.audioDiagnostics=true
                    </Badge>
                  )
                )}
              </span>
            }
            description={t.runtime.audioDiagnosticsDetail}
            control={
              <ToggleSwitch
                checked={audioDiagnostics}
                onChange={(v) =>
                  onUpdateInstance({ ...instance, audioDiagnostics: v })
                }
                label={t.runtime.audioDiagnostics}
              />
            }
          />
        </section>

        {/* Maintenance Toolbox */}
        <section className="space-y-3">
          <SectionTitle>{t.runtime.toolboxSection}</SectionTitle>
          <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-2.5">
            <button
              onClick={backupScores}
              disabled={!activePlayerId}
              className="surface-card px-3.5 py-3 hover:bg-[var(--bg-surface-subtle)] text-left text-[12px] font-medium text-[var(--text-primary)] flex items-center gap-2.5 transition disabled:opacity-40"
            >
              <Database className="w-4 h-4 text-[var(--success-text)] shrink-0" />
              <span>{t.runtime.backupScore}</span>
            </button>

            <button
              onClick={cleanLocks}
              className="surface-card px-3.5 py-3 hover:bg-[var(--bg-surface-subtle)] text-left text-[12px] font-medium text-[var(--text-primary)] flex items-center gap-2.5 transition"
            >
              <Eraser className="w-4 h-4 text-[var(--warn-text)] shrink-0" />
              <span>{t.runtime.cleanLocks}</span>
            </button>

            <button
              onClick={() => openSubDir()}
              className="surface-card px-3.5 py-3 hover:bg-[var(--bg-surface-subtle)] text-left text-[12px] font-medium text-[var(--text-primary)] flex items-center gap-2.5 transition"
            >
              <FolderOpen className="w-4 h-4 text-[var(--accent)] shrink-0" />
              <span>{t.runtime.openGameDir}</span>
            </button>

            <button
              onClick={() => openSubDir("skin")}
              className="surface-card px-3.5 py-3 hover:bg-[var(--bg-surface-subtle)] text-left text-[12px] font-medium text-[var(--text-primary)] flex items-center gap-2.5 transition"
            >
              <FolderOpen className="w-4 h-4 text-[var(--text-secondary)] shrink-0" />
              <span>{t.runtime.openSkinDir}</span>
            </button>

            <button
              onClick={() => openSubDir("screenshot")}
              className="surface-card px-3.5 py-3 hover:bg-[var(--bg-surface-subtle)] text-left text-[12px] font-medium text-[var(--text-primary)] flex items-center gap-2.5 transition"
            >
              <FolderOpen className="w-4 h-4 text-[var(--text-secondary)] shrink-0" />
              <span>{t.runtime.openScreenshotDir}</span>
            </button>

            <button
              onClick={() => openSubDir("ir")}
              className="surface-card px-3.5 py-3 hover:bg-[var(--bg-surface-subtle)] text-left text-[12px] font-medium text-[var(--text-primary)] flex items-center gap-2.5 transition"
            >
              <FolderOpen className="w-4 h-4 text-[var(--text-secondary)] shrink-0" />
              <span>{t.runtime.openIrDir}</span>
            </button>
          </div>

          <div className="surface-card px-4 py-3 flex flex-wrap items-center justify-between gap-3">
            <span className="text-[12px] text-[var(--text-secondary)]">
              {t.runtime.removeInstanceHint}
            </span>
            <button
              onClick={onRemoveInstance}
              className="h-8 px-3 rounded-[6px] border border-[var(--danger-border)] bg-[var(--danger-bg)] text-[var(--danger-text)] hover:brightness-95 text-[12px] font-medium flex items-center gap-1.5 transition"
            >
              <Trash2 className="w-3.5 h-3.5" />
              {t.runtime.removeInstance}
            </button>
          </div>
        </section>
      </div>
    </div>
  );
};
