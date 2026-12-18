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
  DownloadCloud,
  RefreshCw,
  Loader2,
  ArrowRight,
  ChevronDown,
  ChevronUp,
} from "lucide-react";
import { api } from "../api";
import { formatUpdaterError, parseGitHubRateLimitError, releaseFeedNotices } from "../updateFeed";
import { useCoreCapabilities } from "../hooks/useCoreCapabilities";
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
  type BundledRuntimeStatusResult,
  type GameInstance,
  type GameScanResult,
  type UpdaterProgressEvent,
  type WasapiMode,
} from "../types";

function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  if (bytes < 1024) return `${bytes} B`;
  const kb = bytes / 1024;
  if (kb < 1024) return `${kb.toFixed(1)} KB`;
  const mb = kb / 1024;
  if (mb < 1024) return `${mb.toFixed(1)} MB`;
  return `${(mb / 1024).toFixed(2)} GB`;
}

interface Props {
  t: Translations;
  instance: GameInstance;
  scan: GameScanResult | null;
  activePlayerId: string;
  gameRunning: boolean;
  runtimeProgress: UpdaterProgressEvent | null;
  onClearRuntimeProgress: () => void;
  onBusyChange: (busy: boolean) => void;
  onRuntimeAlertChange?: (runtimeUpdate: boolean) => void;
  onGoToUpdates: () => void;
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
  gameRunning,
  runtimeProgress,
  onClearRuntimeProgress,
  onBusyChange,
  onRuntimeAlertChange,
  onGoToUpdates,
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
  const { capabilities: caps } = useCoreCapabilities(
    instance.gameDir,
    instance.selectedCoreJar,
    scan
  );
  const showPerfSection =
    caps.wasapiMode || caps.windowsRawKeyboard || caps.audioDiagnostics;

  const bundledRuntime = React.useMemo(
    () => scan?.runtimes.find((rt) => rt.source === "bundled") ?? null,
    [scan?.runtimes]
  );
  const hasScan = Boolean(scan);
  const bundledExists = Boolean(bundledRuntime?.exists);
  const bundledHomeDir = bundledRuntime?.homeDir ?? "";
  const bundledJavaVersion = bundledRuntime?.version ?? "";

  const [bundledStatus, setBundledStatus] =
    React.useState<BundledRuntimeStatusResult | null>(null);
  const [checkingStatus, setCheckingStatus] = React.useState(false);
  const [checkError, setCheckError] = React.useState<string | null>(null);
  const [retryNonce, setRetryNonce] = React.useState(0);
  // Explicit "retry" bypasses the backend release-feed TTL (still conditional + deduped).
  const forceRefreshNextRef = React.useRef(false);

  const [downloadingRuntime, setDownloadingRuntime] = React.useState(false);
  const [cancellingDownload, setCancellingDownload] = React.useState(false);
  const [showMirror, setShowMirror] = React.useState(false);
  const [mirrorUrl, setMirrorUrl] = React.useState("");
  const [installWarning, setInstallWarning] = React.useState<string | null>(
    null
  );
  const onRuntimeAlertChangeRef = React.useRef(onRuntimeAlertChange);
  onRuntimeAlertChangeRef.current = onRuntimeAlertChange;

  React.useLayoutEffect(() => {
    onBusyChange(downloadingRuntime);
    return () => onBusyChange(false);
  }, [downloadingRuntime, onBusyChange]);

  React.useEffect(() => {
    setInstallWarning(null);
  }, [instance.id, instance.gameDir, instance.selectedCoreJar]);

  React.useEffect(() => {
    const onExternalUpdate = () => {
      setRetryNonce((n) => n + 1);
    };
    window.addEventListener("raja:bundled-runtime-updated", onExternalUpdate);
    return () =>
      window.removeEventListener(
        "raja:bundled-runtime-updated",
        onExternalUpdate
      );
  }, []);

  // Re-evaluate local bundled runtime state on every mount/rescan/update; Rust caches the
  // remote release feed (TTL + dedupe) so this adds zero extra GitHub API requests while
  // never resurrecting stale badges after an upgrade performed on another tab.
  React.useEffect(() => {
    if (!hasScan) return;
    let cancelled = false;
    const forceRefresh = forceRefreshNextRef.current;
    forceRefreshNextRef.current = false;
    setCheckingStatus(true);
    setCheckError(null);
    setBundledStatus(null);
    api
      .checkBundledRuntimeStatus(
        instance.gameDir,
        instance.selectedCoreJar ?? null,
        false,
        forceRefresh
      )
      .then((res) => {
        if (cancelled) return;
        setBundledStatus(res);
        onRuntimeAlertChangeRef.current?.(
          Boolean(res.bundledExists && res.updateAvailable && !res.downgradeBlocked)
        );
      })
      .catch((err) => {
        if (cancelled) return;
        setCheckError(String(err));
      })
      .finally(() => {
        if (!cancelled) setCheckingStatus(false);
      });
    return () => {
      cancelled = true;
    };
  }, [
    hasScan,
    instance.gameDir,
    instance.selectedCoreJar,
    bundledExists,
    bundledHomeDir,
    bundledJavaVersion,
    retryNonce,
  ]);

  const trimmedMirror = mirrorUrl.trim();
  const mirrorInvalid =
    trimmedMirror.length > 0 && !trimmedMirror.startsWith("https://");

  const handleRetryStatusCheck = () => {
    forceRefreshNextRef.current = true;
    setRetryNonce((n) => n + 1);
  };

  const handleDownloadBundledRuntime = async () => {
    if (
      gameRunning ||
      !bundledStatus ||
      bundledStatus.downgradeBlocked ||
      checkingStatus ||
      downloadingRuntime ||
      mirrorInvalid
    ) {
      return;
    }
    setDownloadingRuntime(true);
    setCancellingDownload(false);
    setInstallWarning(null);
    onClearRuntimeProgress();
    try {
      const res = await api.installBundledRuntime({
        gameDir: instance.gameDir,
        selectedCoreJar: instance.selectedCoreJar ?? null,
        manifest: bundledStatus.manifest,
        runtimeAssetUrl: bundledStatus.runtimeAssetUrl,
        mirrorBaseUrl: trimmedMirror || null,
        allowUpdateExisting: false,
      });
      onRuntimeAlertChangeRef.current?.(false);
      onClearRuntimeProgress();
      await onRescan();
      setRetryNonce((n) => n + 1);

      const rawInstalledVer = res.installedRuntime?.version?.trim();
      const installedJavaVer =
        rawInstalledVer && rawInstalledVer.toLowerCase() !== "unknown"
          ? rawInstalledVer
          : String(bundledStatus.expectedJavaMajor);

      if (!res.compatibleWithPlay) {
        const reason =
          res.playIncompatibilityReason || t.runtime.bundledIncompatibleWarn;
        setInstallWarning(reason);
        notify(reason, true);
      } else if (
        !res.compatibleWithConfig &&
        res.configIncompatibilityReason
      ) {
        setInstallWarning(res.configIncompatibilityReason);
        notify(
          `${t.runtime.bundledInstallSuccess} (${res.tag} · Java ${installedJavaVer})`
        );
      } else {
        notify(
          `${t.runtime.bundledInstallSuccess} (${res.tag} · Java ${installedJavaVer})`
        );
      }
    } catch (e) {
      notify(String(e), true);
    } finally {
      setDownloadingRuntime(false);
      setCancellingDownload(false);
    }
  };

  const handleCancelDownload = async () => {
    setCancellingDownload(true);
    try {
      await api.cancelUpdater();
    } catch (e) {
      notify(String(e), true);
    }
  };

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

          <div className="grid grid-cols-1 md:grid-cols-2 gap-2.5 items-start">
            {(scan?.runtimes || []).map((rt) => {
              const selected = instance.runtimeMode === rt.source;
              const isBundled = rt.source === "bundled";
              const targetDirDisplay =
                bundledStatus?.installTargetDir || `${instance.gameDir}\\runtime`;
              const pct = Math.max(
                0,
                Math.min(100, runtimeProgress?.percent ?? 0)
              );

              return (
                <div
                  key={rt.source + rt.homeDir}
                  className={`relative rounded-[10px] border transition flex flex-col ${
                    selected
                      ? "bg-[var(--accent-soft)]/35 border-[var(--accent)] shadow-[0_1px_3px_rgba(0,103,192,0.1)]"
                      : "bg-[var(--bg-surface)] border-[var(--border-subtle)] hover:border-[var(--border-strong)] shadow-[0_1px_2px_rgba(15,23,42,0.03)]"
                  }`}
                >
                  {selected && (
                    <span className="absolute left-0 top-3 bottom-3 w-[3px] rounded-r-full bg-[var(--accent)]" />
                  )}
                  <button
                    type="button"
                    disabled={downloadingRuntime}
                    onClick={() =>
                      onUpdateInstance({
                        ...instance,
                        runtimeMode: rt.source,
                      })
                    }
                    className="w-full text-left p-3.5 disabled:opacity-70 disabled:cursor-not-allowed"
                  >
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

                  {isBundled && !rt.exists && (
                    <div className="px-3.5 pb-3.5 pt-2.5 border-t border-[var(--border-subtle)] space-y-2.5">
                      {bundledStatus?.downgradeBlocked && (
                        <div className="rounded-[7px] border border-[var(--warn-border)] bg-[var(--warn-bg)] text-[var(--warn-text)] px-2.5 py-2 text-[11.5px] flex items-start gap-2">
                          <AlertTriangle className="w-3.5 h-3.5 shrink-0 mt-0.5" />
                          <span className="leading-snug">
                            {t.updates.runtimeDowngradeBlocked}
                            {bundledStatus.installedBuildId != null
                              ? ` (#${bundledStatus.installedBuildId} → #${bundledStatus.latestBuildId})`
                              : ""}
                          </span>
                        </div>
                      )}

                      {releaseFeedNotices(bundledStatus?.releaseFeed, t).map(
                        (notice) => (
                          <div
                            key={notice}
                            className="rounded-[7px] border border-[var(--warn-border)] bg-[var(--warn-bg)] text-[var(--warn-text)] px-2.5 py-2 text-[11.5px] flex items-start gap-2"
                          >
                            <AlertTriangle className="w-3.5 h-3.5 shrink-0 mt-0.5" />
                            <span className="leading-snug">{notice}</span>
                          </div>
                        )
                      )}

                      {bundledStatus?.targetCoreCompatibilityWarning && (
                        <div className="rounded-[7px] border border-[var(--warn-border)] bg-[var(--warn-bg)] text-[var(--warn-text)] px-2.5 py-2 text-[11.5px] flex items-start gap-2">
                          <AlertTriangle className="w-3.5 h-3.5 shrink-0 mt-0.5" />
                          <span className="leading-snug">
                            {bundledStatus.targetCoreCompatibilityWarning}
                          </span>
                        </div>
                      )}

                      {installWarning && (
                        <div className="rounded-[7px] border border-[var(--warn-border)] bg-[var(--warn-bg)] text-[var(--warn-text)] px-2.5 py-2 text-[11.5px] flex items-start gap-2">
                          <AlertTriangle className="w-3.5 h-3.5 shrink-0 mt-0.5" />
                          <span className="leading-snug">{installWarning}</span>
                        </div>
                      )}

                      {gameRunning && (
                        <div className="rounded-[7px] border border-[var(--warn-border)] bg-[var(--warn-bg)] text-[var(--warn-text)] px-2.5 py-1.5 text-[11.5px] flex items-center gap-1.5">
                          <AlertTriangle className="w-3.5 h-3.5 shrink-0" />
                          <span>{t.runtime.bundledGameRunningWarn}</span>
                        </div>
                      )}

                      {/* Mirror toggle & collapsible input */}
                      <div className="space-y-1.5">
                        <button
                          type="button"
                          disabled={downloadingRuntime}
                          onClick={() => setShowMirror((v) => !v)}
                          className="text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] inline-flex items-center gap-1 disabled:opacity-50"
                        >
                          {showMirror ? (
                            <ChevronUp className="w-3 h-3" />
                          ) : (
                            <ChevronDown className="w-3 h-3" />
                          )}
                          <span>{t.runtime.bundledMirrorToggle}</span>
                        </button>
                        {showMirror && (
                          <div className="space-y-1">
                            <input
                              type="url"
                              value={mirrorUrl}
                              disabled={downloadingRuntime}
                              onChange={(e) => setMirrorUrl(e.target.value)}
                              placeholder={t.runtime.bundledMirrorPlaceholder}
                              className="fluent-input w-full h-7 px-2 text-[11px] font-mono"
                            />
                            {mirrorInvalid && (
                              <div className="text-[11px] text-[var(--danger-text)]">
                                {t.runtime.bundledMirrorInvalid}
                              </div>
                            )}
                          </div>
                        )}
                      </div>

                      {/* Download progress bar */}
                      {downloadingRuntime && (
                        <div className="rounded-[7px] border border-[var(--accent-border)] bg-[var(--accent-soft)]/50 px-2.5 py-2 space-y-1.5">
                          <div className="flex items-center justify-between gap-2 text-[11px]">
                            <span className="text-[var(--text-primary)] truncate">
                              {runtimeProgress?.message ||
                                t.runtime.downloadingBundled}
                            </span>
                            <span className="font-mono text-[var(--text-secondary)] tabular-nums shrink-0">
                              {runtimeProgress && runtimeProgress.totalBytes > 0
                                ? `${formatBytes(runtimeProgress.currentBytes)} / ${formatBytes(runtimeProgress.totalBytes)} (${pct.toFixed(0)}%)`
                                : `${pct.toFixed(0)}%`}
                            </span>
                          </div>
                          <div className="h-1.5 w-full rounded-full bg-black/10 dark:bg-white/10 overflow-hidden">
                            <div
                              className="h-full origin-left rounded-full bg-[var(--accent)] transition-transform duration-150"
                              style={{ transform: `scaleX(${pct / 100})` }}
                            />
                          </div>
                        </div>
                      )}

                      {/* Footer row: info on left, primary Download (or Cancel) at bottom-right */}
                      <div className="flex items-end justify-between gap-2.5 pt-0.5">
                        <div className="min-w-0 flex-1 space-y-0.5 text-[11px]">
                          <div
                            className="font-mono text-[var(--text-tertiary)] truncate"
                            title={targetDirDisplay}
                          >
                            {t.runtime.bundledTargetDir}: {targetDirDisplay}
                          </div>
                          {checkingStatus ? (
                            <div className="text-[var(--text-secondary)] flex items-center gap-1.5">
                              <Loader2 className="w-3 h-3 animate-spin shrink-0" />
                              <span>{t.runtime.bundledChecking}</span>
                            </div>
                          ) : checkError ? (
                            <div className="text-[var(--danger-text)] flex flex-wrap items-center gap-1.5">
                              <span className="truncate" title={formatUpdaterError(checkError, t)}>
                                {parseGitHubRateLimitError(checkError)
                                  ? formatUpdaterError(checkError, t)
                                  : t.runtime.bundledCheckFailed}
                              </span>
                              <button
                                type="button"
                                onClick={handleRetryStatusCheck}
                                className="inline-flex items-center gap-1 underline font-medium text-[var(--accent-text)]"
                              >
                                <RefreshCw className="w-3 h-3" />
                                {t.runtime.bundledRetryCheck}
                              </button>
                            </div>
                          ) : bundledStatus ? (
                            <div
                              className="text-[var(--text-secondary)] font-mono truncate"
                              title={`${t.updates.runtimeComponentId}: ${bundledStatus.latestRuntimeVersion}`}
                            >
                              {bundledStatus.latestTag} · Java{" "}
                              {bundledStatus.expectedJavaMajor} ·{" "}
                              {t.runtime.bundledSizeLabel}{" "}
                              {formatBytes(bundledStatus.runtimeSizeBytes)}
                            </div>
                          ) : null}
                        </div>

                        <div className="flex items-center gap-1.5 shrink-0">
                          {downloadingRuntime ? (
                            <button
                              type="button"
                              disabled={cancellingDownload}
                              onClick={handleCancelDownload}
                              className="h-7 px-2.5 rounded-[6px] border border-[var(--danger-border)] bg-[var(--danger-bg)] text-[var(--danger-text)] text-[11.5px] font-medium inline-flex items-center gap-1 disabled:opacity-50"
                            >
                              <XCircle className="w-3.5 h-3.5" />
                              {cancellingDownload
                                ? t.runtime.bundledCancelling
                                : t.runtime.bundledCancel}
                            </button>
                          ) : (
                            <button
                              type="button"
                              disabled={
                                gameRunning ||
                                !bundledStatus ||
                                Boolean(bundledStatus.downgradeBlocked) ||
                                checkingStatus ||
                                downloadingRuntime ||
                                mirrorInvalid
                              }
                              onClick={handleDownloadBundledRuntime}
                              className="fluent-btn-primary h-7 px-3 rounded-[6px] text-[11.5px] font-medium inline-flex items-center gap-1.5 disabled:opacity-40"
                            >
                              <DownloadCloud className="w-3.5 h-3.5" />
                              {t.runtime.downloadBundled}
                            </button>
                          )}
                        </div>
                      </div>
                    </div>
                  )}

                  {isBundled &&
                    rt.exists &&
                    (installWarning ||
                      bundledStatus?.downgradeBlocked ||
                      bundledStatus?.updateAvailable ||
                      releaseFeedNotices(bundledStatus?.releaseFeed, t).length > 0) && (
                      <div className="px-3.5 pb-3 pt-2 border-t border-[var(--border-subtle)] space-y-2">
                        {installWarning && (
                          <div className="rounded-[7px] border border-[var(--warn-border)] bg-[var(--warn-bg)] text-[var(--warn-text)] px-2.5 py-2 text-[11.5px] flex items-start gap-2">
                            <AlertTriangle className="w-3.5 h-3.5 shrink-0 mt-0.5" />
                            <span className="leading-snug">
                              {installWarning}
                            </span>
                          </div>
                        )}
                        {bundledStatus?.downgradeBlocked && (
                          <div className="rounded-[7px] border border-[var(--warn-border)] bg-[var(--warn-bg)] text-[var(--warn-text)] px-2.5 py-2 text-[11.5px] flex items-start gap-2">
                            <AlertTriangle className="w-3.5 h-3.5 shrink-0 mt-0.5" />
                            <span className="leading-snug">
                              {t.updates.runtimeDowngradeBlocked}
                              {bundledStatus.installedBuildId != null
                                ? ` (#${bundledStatus.installedBuildId} → #${bundledStatus.latestBuildId})`
                                : ""}
                            </span>
                          </div>
                        )}
                        {releaseFeedNotices(bundledStatus?.releaseFeed, t).map(
                          (notice) => (
                            <div
                              key={notice}
                              className="rounded-[7px] border border-[var(--warn-border)] bg-[var(--warn-bg)] text-[var(--warn-text)] px-2.5 py-2 text-[11.5px] flex items-start gap-2"
                            >
                              <AlertTriangle className="w-3.5 h-3.5 shrink-0 mt-0.5" />
                              <span className="leading-snug">{notice}</span>
                            </div>
                          )
                        )}
                        {bundledStatus?.updateAvailable &&
                          !bundledStatus.downgradeBlocked && (
                          <div className="flex items-center justify-between gap-2 text-[11.5px]">
                            <span className="text-[var(--accent-text)] font-medium truncate">
                              {t.runtime.bundledUpdateAvailable}:{" "}
                              <span className="font-mono">
                                {bundledStatus.latestTag}
                              </span>
                            </span>
                            <button
                              type="button"
                              onClick={onGoToUpdates}
                              className="fluent-btn-secondary h-7 px-2.5 rounded-[6px] text-[11px] font-medium inline-flex items-center gap-1 shrink-0"
                            >
                              {t.runtime.bundledGoToUpdates}
                              <ArrowRight className="w-3 h-3" />
                            </button>
                          </div>
                        )}
                      </div>
                    )}
                </div>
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
        {showPerfSection && (
        <section className="space-y-2">
          <div>
            <SectionTitle>{t.runtime.perfSection}</SectionTitle>
            <p className="text-[12px] text-[var(--text-secondary)] -mt-1 mb-1">
              {t.runtime.perfSubtitle}
            </p>
          </div>

          {caps.wasapiMode && (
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
          )}

          {caps.windowsRawKeyboard && (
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
          )}

          {caps.audioDiagnostics && (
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
          )}
        </section>
        )}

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
