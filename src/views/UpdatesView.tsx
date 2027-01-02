import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { openUrl } from "@tauri-apps/plugin-opener";
import {
  AlertTriangle,
  ArrowRight,
  CheckCircle2,
  Cpu,
  DownloadCloud,
  ExternalLink,
  FolderOpen,
  History,
  Loader2,
  PackageCheck,
  Puzzle,
  RefreshCw,
  RotateCcw,
  Settings2,
  ShieldAlert,
  Sparkles,
  XCircle,
} from "lucide-react";
import { api } from "../api";
import {
  Badge,
  ExpanderCard,
  PageHeader,
  SectionTitle,
  SettingsRow,
  ToggleSwitch,
  type BadgeTone,
} from "../components/ui";
import { ModUpdatesPanel } from "../components/ModUpdatesPanel";
import { launcherCopy } from "../i18n/launcher";
import type { Translations } from "../i18n";
import {
  formatUpdaterError,
  isStaleCacheFeed,
  releaseFeedNotices,
} from "../updateFeed";
import {
  hasEnhancedCoreOrDepsUpdate,
  normalizeInstanceUpdateChannel,
  type BundledRuntimeStatusResult,
  type EnhancedApplyResult,
  type EnhancedManifest,
  type EnhancedUpdateCheckResult,
  type EnhancedUpdatePlan,
  type GameInstance,
  type InstalledEnhancedState,
  type InstanceUpdateChannel,
  type Language,
  type LauncherData,
  type LauncherUpdateCheckResult,
  type OfflineEnhancedInspectResult,
  type ReleaseFeedInfo,
  type StartupUpdateAlert,
  type UpdaterProgressEvent,
} from "../types";

export type UpdatesSection = "game" | "launcher" | "runtime" | "mods";

interface Props {
  language: Language;
  section: UpdatesSection;
  onSectionChange: (next: UpdatesSection) => void;
  onBusyChange: (busy: boolean) => void;
  t: Translations;
  activeInstance: GameInstance | null;
  gameRunning: boolean;
  launcherVersion: string;
  enhancedProgress: UpdaterProgressEvent | null;
  launcherProgress: UpdaterProgressEvent | null;
  runtimeProgress: UpdaterProgressEvent | null;
  onClearEnhancedProgress: () => void;
  onClearLauncherProgress: () => void;
  onClearRuntimeProgress: () => void;
  updateAlert: StartupUpdateAlert;
  onUpdateAlertPatch: (patch: Partial<StartupUpdateAlert>) => void;
  onEnhancedApplied: (result: EnhancedApplyResult) => Promise<void>;
  onEnhancedRolledBack: (gameDir: string) => Promise<void>;
  savedMirrorBaseUrl: string;
  onMirrorBaseUrlSaved: (url: string | null) => void;
  onLauncherDataUpdated?: (data: LauncherData) => void;
  onRuntimeUpdated: () => Promise<void>;
  onGoToPlay?: () => void;
  notify: (msg: string, isError?: boolean) => void;
}

function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  if (bytes < 1024) return `${bytes} B`;
  const kb = bytes / 1024;
  if (kb < 1024) return `${kb.toFixed(1)} KB`;
  const mb = kb / 1024;
  if (mb < 1024) return `${mb.toFixed(1)} MB`;
  return `${(mb / 1024).toFixed(2)} GB`;
}

function shortSha(sha?: string | null, len = 12): string {
  if (!sha) return "—";
  return sha.length > len ? sha.slice(0, len) : sha;
}

function joinWinPath(dir: string, file: string): string {
  const trimmed = dir.replace(/[\\/]+$/, "");
  return `${trimmed}\\${file}`;
}

function normalizeDirPath(dir: string): string {
  return dir.trim().replaceAll("\\", "/").replace(/\/+$/, "").toLowerCase();
}

function normalizeRelJarPath(relPath?: string | null): string {
  return (relPath ?? "").trim().replace(/\\/g, "/").replace(/^\.\//, "").toLowerCase();
}

function resolveTargetCoreJarPath(manifest?: EnhancedManifest | null): string {
  const raw = manifest?.components?.core?.coreJarPath?.trim();
  if (raw) {
    const norm = raw.replace(/\\/g, "/").replace(/^\.\//, "");
    const matched = manifest?.components?.core?.managedFiles?.find(
      (f) => f.path.toLowerCase() === norm.toLowerCase()
    );
    if (matched) return matched.path;
    return norm;
  }
  return "lib/beatoraja-e-0.9.0.jar";
}

function getPlanModeMeta(
  mode: string,
  t: Translations,
  staleCache = false
): { label: string; tone: BadgeTone } {
  switch (mode) {
    case "fresh_install":
      return { label: t.updates.modeFreshInstall, tone: "accent" };
    case "up_to_date":
      return staleCache
        ? { label: t.updates.modeMatchesStaleCache, tone: "warn" }
        : { label: t.updates.modeUpToDate, tone: "success" };
    case "upgrade":
      return { label: t.updates.modeUpgrade, tone: "accent" };
    case "first_adoption_exact":
      return { label: t.updates.modeFirstAdoptExact, tone: "success" };
    case "first_adoption_needs_confirm":
      return { label: t.updates.modeFirstAdoptConfirm, tone: "warn" };
    default:
      return { label: mode, tone: "neutral" };
  }
}

const ProgressPanel: React.FC<{
  progress: UpdaterProgressEvent | null;
  stageLabel: string;
  active: boolean;
}> = ({ progress, stageLabel, active }) => {
  if (!progress && !active) return null;
  const pct = Math.max(0, Math.min(100, progress?.percent ?? 0));
  const total = progress?.totalBytes ?? 0;
  const current = progress?.currentBytes ?? 0;

  return (
    <div className="rounded-[8px] border border-[var(--accent-border)] bg-[var(--accent-soft)]/55 px-3.5 py-2.5 space-y-2">
      <div className="flex items-center justify-between gap-2 text-[12px]">
        <div className="flex items-center gap-2 min-w-0">
          {active && (
            <Loader2 className="w-3.5 h-3.5 text-[var(--accent)] animate-spin shrink-0" />
          )}
          <Badge tone="accent" className="shrink-0">
            {stageLabel}: {progress?.stage || "working"}
          </Badge>
          <span className="text-[var(--text-primary)] truncate">
            {progress?.message || "..."}
          </span>
        </div>
        <span className="text-[var(--text-secondary)] font-mono text-[11px] tabular-nums shrink-0">
          {total > 0
            ? `${formatBytes(current)} / ${formatBytes(total)} (${pct.toFixed(0)}%)`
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
  );
};

/** Explains stale-cache / manifest-fallback results caused by the GitHub API rate limit. */
const ReleaseFeedNotices: React.FC<{
  feed?: ReleaseFeedInfo | null;
  t: Translations;
}> = ({ feed, t }) => {
  const notices = releaseFeedNotices(feed, t);
  if (notices.length === 0) return null;
  return (
    <>
      {notices.map((notice) => (
        <div
          key={notice}
          className="rounded-[8px] border border-[var(--warn-border)] bg-[var(--warn-bg)] text-[var(--warn-text)] px-3 py-2 text-[12px] flex items-start gap-2"
        >
          <AlertTriangle className="w-4 h-4 shrink-0 mt-0.5" />
          <span>{notice}</span>
        </div>
      ))}
    </>
  );
};

export const UpdatesView: React.FC<Props> = ({
  language,
  section,
  onSectionChange,
  onBusyChange,
  t,
  activeInstance,
  gameRunning,
  launcherVersion,
  enhancedProgress,
  launcherProgress,
  runtimeProgress,
  onClearEnhancedProgress,
  onClearLauncherProgress,
  onClearRuntimeProgress,
  updateAlert,
  onUpdateAlertPatch,
  onEnhancedApplied,
  onEnhancedRolledBack,
  savedMirrorBaseUrl,
  onMirrorBaseUrlSaved,
  onLauncherDataUpdated,
  onRuntimeUpdated,
  onGoToPlay,
  notify,
}) => {
  // === Section A: beatoraja Enhanced state ===
  const c = launcherCopy[language];
  const [planDirectory, setPlanDirectory] = useState("");
  const [choosingFolder, setChoosingFolder] = useState(false);
  const [targetDir, setTargetDir] = useState<string>(
    activeInstance?.gameDir ?? ""
  );
  const manualDirEditedRef = useRef(false);

  const [installedState, setInstalledState] =
    useState<InstalledEnhancedState | null>(null);
  const [hasRollback, setHasRollback] = useState(false);
  const [allInstances, setAllInstances] = useState<GameInstance[]>(
    activeInstance ? [activeInstance] : []
  );
  const [loadingDirInfo, setLoadingDirInfo] = useState(false);

  const [includePrerelease, setIncludePrerelease] = useState(false);
  const [mirrorBaseUrl, setMirrorBaseUrl] = useState(savedMirrorBaseUrl);
  const [savingMirror, setSavingMirror] = useState(false);
  const [savingChannel, setSavingChannel] = useState(false);
  const [customInstanceName, setCustomInstanceName] = useState("");
  const [advancedOpen, setAdvancedOpen] = useState(false);

  const [offlineOpen, setOfflineOpen] = useState(false);
  const [offlineBundleDir, setOfflineBundleDir] = useState("");
  const [inspectingOffline, setInspectingOffline] = useState(false);
  const [applyingOffline, setApplyingOffline] = useState(false);
  const [offlineInspect, setOfflineInspect] =
    useState<OfflineEnhancedInspectResult | null>(null);
  const [offlineError, setOfflineError] = useState<string | null>(null);
  const [offlineConfirmChecked, setOfflineConfirmChecked] = useState(false);

  useEffect(() => {
    setMirrorBaseUrl(savedMirrorBaseUrl);
  }, [savedMirrorBaseUrl]);

  const [checkingEnhanced, setCheckingEnhanced] = useState(false);
  const [planningEnhanced, setPlanningEnhanced] = useState(false);
  const [applyingEnhanced, setApplyingEnhanced] = useState(false);
  const [rollingBack, setRollingBack] = useState(false);
  const [recoveringTx, setRecoveringTx] = useState(false);
  const [cancelling, setCancelling] = useState(false);

  const [enhancedCheck, setEnhancedCheck] =
    useState<EnhancedUpdateCheckResult | null>(null);
  const [enhancedPlan, setEnhancedPlan] = useState<EnhancedUpdatePlan | null>(
    null
  );
  const [confirmGateChecked, setConfirmGateChecked] = useState(false);
  const [bindEnhancedCore, setBindEnhancedCore] = useState(false);
  const [rollbackConfirmOpen, setRollbackConfirmOpen] = useState(false);
  const [lastApplyResult, setLastApplyResult] =
    useState<EnhancedApplyResult | null>(null);

  // === Section B: RajaLauncher self-update state ===
  const [checkingLauncher, setCheckingLauncher] = useState(false);
  const [updatingLauncher, setUpdatingLauncher] = useState(false);
  const [launcherCheck, setLauncherCheck] =
    useState<LauncherUpdateCheckResult | null>(null);

  // === Section C: Standalone Java Runtime state ===
  const [checkingRuntime, setCheckingRuntime] = useState(false);
  const [installingRuntime, setInstallingRuntime] = useState(false);
  const [runtimeStatus, setRuntimeStatus] =
    useState<BundledRuntimeStatusResult | null>(null);
  const [runtimeCheckError, setRuntimeCheckError] = useState<string | null>(
    null
  );
  const [runtimeResultWarning, setRuntimeResultWarning] = useState<
    string | null
  >(null);

  const runtimeCheckKey = `${activeInstance?.gameDir ?? ""}|${
    activeInstance?.selectedCoreJar ?? ""
  }|${includePrerelease ? "1" : "0"}`;
  const runtimeCheckAttemptedKeyRef = useRef<string | null>(null);
  const runtimeCheckSeqRef = useRef(0);
  const runtimeCheckKeyRef = useRef(runtimeCheckKey);
  runtimeCheckKeyRef.current = runtimeCheckKey;
  const checkingRuntimeRef = useRef(false);
  const installingRuntimeRef = useRef(false);
  installingRuntimeRef.current = installingRuntime;
  const isMountedRef = useRef(true);
  useEffect(() => {
    isMountedRef.current = true;
    return () => {
      isMountedRef.current = false;
    };
  }, []);

  const enhancedBusy =
    choosingFolder ||
    checkingEnhanced ||
    planningEnhanced ||
    applyingEnhanced ||
    rollingBack ||
    recoveringTx ||
    inspectingOffline ||
    applyingOffline;
  const anyUpdaterBusy =
    enhancedBusy ||
    updatingLauncher ||
    checkingLauncher ||
    checkingRuntime ||
    installingRuntime;
  React.useLayoutEffect(() => {
    onBusyChange(anyUpdaterBusy);
    return () => onBusyChange(false);
  }, [anyUpdaterBusy, onBusyChange]);

  // Sync default targetDir with activeInstance when user hasn't manually overridden it
  useEffect(() => {
    if (!manualDirEditedRef.current && activeInstance?.gameDir) {
      setTargetDir(activeInstance.gameDir);
      setEnhancedCheck(null);
      setLastApplyResult(null);
      setConfirmGateChecked(false);
      setEnhancedPlan(null);
      setRollbackConfirmOpen(false);
      setOfflineInspect(null);
      setOfflineConfirmChecked(false);
      setOfflineError(null);
    }
  }, [activeInstance?.gameDir]);

  const refreshInstancesList = useCallback(async () => {
    try {
      const data = await api.getLauncherData();
      setAllInstances(data.instances);
    } catch {
      if (activeInstance) {
        setAllInstances((prev) =>
          prev.some((i) => i.id === activeInstance.id)
            ? prev.map((i) => (i.id === activeInstance.id ? activeInstance : i))
            : [...prev, activeInstance]
        );
      }
    }
  }, [activeInstance]);

  useEffect(() => {
    refreshInstancesList();
  }, [refreshInstancesList]);

  const inspectionId = useRef(0);
  const refreshDirInspection = useCallback(
    async (dir: string) => {
      const request = ++inspectionId.current;
      const trimmed = dir.trim();
      if (!trimmed) {
        setLoadingDirInfo(false);
        setInstalledState(null);
        setHasRollback(false);
        return;
      }
      setLoadingDirInfo(true);
      setHasRollback(false);
      setInstalledState(null);
      try {
        const [st, rbExists] = await Promise.all([
          api.getEnhancedInstallState(trimmed),
          api.pathExists(joinWinPath(trimmed, ".raja-enhanced-rollback.json")),
        ]);
        if (request !== inspectionId.current) return;
        setInstalledState(st);
        setHasRollback(Boolean(st && rbExists));
      } catch {
        if (request !== inspectionId.current) return;
        setInstalledState(null);
        setHasRollback(false);
      } finally {
        if (request === inspectionId.current) setLoadingDirInfo(false);
      }
      await refreshInstancesList();
    },
    [refreshInstancesList]
  );

  useEffect(() => {
    refreshDirInspection(targetDir);
  }, [targetDir, refreshDirInspection]);

  const matchingInstance = useMemo(() => {
    const normTarget = normalizeDirPath(targetDir);
    if (!normTarget) return null;
    if (
      activeInstance &&
      normalizeDirPath(activeInstance.gameDir) === normTarget
    ) {
      return activeInstance;
    }
    return (
      allInstances.find(
        (inst) => normalizeDirPath(inst.gameDir) === normTarget
      ) ?? null
    );
  }, [targetDir, activeInstance, allInstances]);

  const sameDirInstances = useMemo(() => {
    const normTarget = normalizeDirPath(targetDir);
    if (!normTarget) return [] as GameInstance[];
    const byId = new Map<string, GameInstance>();
    for (const inst of allInstances) {
      if (normalizeDirPath(inst.gameDir) === normTarget) {
        byId.set(inst.id, inst);
      }
    }
    if (
      activeInstance &&
      normalizeDirPath(activeInstance.gameDir) === normTarget
    ) {
      byId.set(activeInstance.id, activeInstance);
    }
    return Array.from(byId.values());
  }, [targetDir, activeInstance, allInstances]);

  const targetPath = matchingInstance?.gameDir || targetDir.trim();
  const instanceChannel = useMemo(
    () => normalizeInstanceUpdateChannel(matchingInstance?.updateChannel),
    [matchingInstance?.updateChannel]
  );
  const getChannelBlockMessage = useCallback(
    (
      manifestChannel?: string | null,
      betaDirNeedsExplicit = false
    ): string | null => {
      const isEnhancedManifest =
        !manifestChannel || manifestChannel.toLowerCase() === "enhanced";
      // Check ALL registrations sharing this physical directory regardless of list order.
      for (const inst of sameDirInstances) {
        const ch = normalizeInstanceUpdateChannel(inst.updateChannel);
        if (ch === "unmanaged") {
          return t.updates.updateChannelBlockedUnmanaged;
        }
        if (ch === "enhanced_dev" && isEnhancedManifest) {
          return t.updates.updateChannelBlockedDev;
        }
      }
      if (betaDirNeedsExplicit && isEnhancedManifest) {
        const allExplicitEnhanced =
          sameDirInstances.length > 0 &&
          sameDirInstances.every(
            (inst) =>
              normalizeInstanceUpdateChannel(inst.updateChannel) === "enhanced"
          );
        if (!allExplicitEnhanced) {
          return t.updates.updateChannelBlockedBetaDir;
        }
      }
      return null;
    },
    [sameDirInstances, t]
  );
  const onlineChannelBlock = useMemo(
    () =>
      getChannelBlockMessage(
        enhancedCheck?.manifest.channel ?? "enhanced",
        Boolean(enhancedPlan?.betaDirRequiresExplicitChannel)
      ),
    [
      getChannelBlockMessage,
      enhancedCheck?.manifest.channel,
      enhancedPlan?.betaDirRequiresExplicitChannel,
    ]
  );
  const offlineChannelBlock = useMemo(
    () =>
      getChannelBlockMessage(
        offlineInspect?.manifest.channel ?? "enhanced",
        Boolean(offlineInspect?.plan.betaDirRequiresExplicitChannel)
      ),
    [
      getChannelBlockMessage,
      offlineInspect?.manifest.channel,
      offlineInspect?.plan.betaDirRequiresExplicitChannel,
    ]
  );
  const handleUpdateChannelChange = async (next: InstanceUpdateChannel) => {
    if (!matchingInstance) return;
    setSavingChannel(true);
    try {
      const updated = await api.setInstanceUpdateChannel(
        matchingInstance.id,
        next
      );
      setAllInstances(updated.instances);
      onLauncherDataUpdated?.(updated);
      setConfirmGateChecked(false);
      setOfflineConfirmChecked(false);
      notify(t.updates.updateChannelSavedToast);
    } catch (e) {
      notify(formatUpdaterError(e, t), true);
    } finally {
      setSavingChannel(false);
    }
  };
  const targetCoreJarPath = useMemo(
    () => resolveTargetCoreJarPath(enhancedCheck?.manifest),
    [enhancedCheck?.manifest]
  );

  const coreDiffersFromTarget = useMemo(() => {
    if (!matchingInstance) return false;
    return (
      normalizeRelJarPath(matchingInstance.selectedCoreJar) !==
      normalizeRelJarPath(targetCoreJarPath)
    );
  }, [matchingInstance, targetCoreJarPath]);

  const hasCustomRuntime = useMemo(() => {
    if (!matchingInstance) return false;
    return (
      matchingInstance.runtimeMode === "custom" ||
      Boolean(matchingInstance.customJavaPath?.trim())
    );
  }, [matchingInstance]);

  const showBindCoreOptIn = Boolean(
    matchingInstance && (coreDiffersFromTarget || hasCustomRuntime)
  );

  // Keep bindEnhancedCore unchecked by default whenever the target dir, matching instance, or target core changes
  useEffect(() => {
    setBindEnhancedCore(false);
  }, [targetDir, matchingInstance?.id, targetCoreJarPath]);

  const runPlanForDir = useCallback(
    async (dir: string, checkRes: EnhancedUpdateCheckResult) => {
      const trimmed = dir.trim();
      if (!trimmed) {
        setEnhancedPlan(null);
        return;
      }
      setPlanningEnhanced(true);
      setEnhancedPlan(null);
      setConfirmGateChecked(false);
      try {
        const plan = await api.planEnhancedUpdate(trimmed, checkRes.manifest);
        setPlanDirectory(normalizeDirPath(trimmed));
        setEnhancedPlan(plan);
        setConfirmGateChecked(false);
      } catch (e) {
        setEnhancedPlan(null);
        notify(String(e), true);
      } finally {
        setPlanningEnhanced(false);
      }
    },
    [notify]
  );

  const handleChooseFolder = async () => {
    setChoosingFolder(true);
    const selected = await openDialog({
      directory: true,
      multiple: false,
      title: t.updates.chooseNewFolder,
    }).catch(error => { notify(String(error), true); return null; }).finally(() => setChoosingFolder(false));
    if (typeof selected !== "string") return;
    manualDirEditedRef.current = true;
    setTargetDir(selected);
    setConfirmGateChecked(false);
    setOfflineInspect(null);
    setOfflineConfirmChecked(false);
    setOfflineError(null);
    setRollbackConfirmOpen(false);
    setLastApplyResult(null);
    if (enhancedCheck) {
      await runPlanForDir(selected, enhancedCheck);
    }
  };

  const handleUseActiveInstance = async () => {
    if (!activeInstance?.gameDir) return;
    manualDirEditedRef.current = false;
    setLastApplyResult(null);
    setTargetDir(activeInstance.gameDir);
    setConfirmGateChecked(false);
    setOfflineInspect(null);
    setOfflineConfirmChecked(false);
    setOfflineError(null);
    setRollbackConfirmOpen(false);
    if (enhancedCheck) {
      await runPlanForDir(activeInstance.gameDir, enhancedCheck);
    }
  };

  const handleCheckEnhanced = async () => {
    const trimmed = targetPath;
    setCheckingEnhanced(true);
    setEnhancedCheck(null);
    setEnhancedPlan(null);
    setConfirmGateChecked(false);
    setLastApplyResult(null);
    setRollbackConfirmOpen(false);
    onClearEnhancedProgress();
    try {
      const res = await api.checkEnhancedUpdate(
        trimmed ? trimmed : null,
        includePrerelease
      );
      setEnhancedCheck(res);
      setInstalledState(res.installedState);
      if (
        !activeInstance ||
        (trimmed &&
          normalizeDirPath(trimmed) === normalizeDirPath(activeInstance.gameDir))
      ) {
        onUpdateAlertPatch({
          gameUpdate: hasEnhancedCoreOrDepsUpdate(res),
        });
      }
      if (trimmed) {
        await runPlanForDir(trimmed, res);
      } else {
        setEnhancedPlan(null);
      }
    } catch (e) {
      notify(formatUpdaterError(e, t), true);
    } finally {
      setCheckingEnhanced(false);
    }
  };

  const trimmedMirror = mirrorBaseUrl.trim();
  const mirrorInvalid =
    trimmedMirror.length > 0 && !trimmedMirror.startsWith("https://");
  const mirrorDirty = trimmedMirror !== savedMirrorBaseUrl.trim();

  const handleSaveMirrorUrl = async (nextRaw: string | null) => {
    const cleaned = nextRaw?.trim() || null;
    if (cleaned && !cleaned.startsWith("https://")) {
      notify(t.updates.mirrorInvalidHttps, true);
      return;
    }
    setSavingMirror(true);
    try {
      const saved = await api.saveUpdateMirrorUrl(cleaned);
      setMirrorBaseUrl(saved ?? "");
      onMirrorBaseUrlSaved(saved);
      notify(saved ? t.updates.mirrorSavedToast : t.updates.mirrorClearedToast);
    } catch (e) {
      notify(formatUpdaterError(e, t), true);
    } finally {
      setSavingMirror(false);
    }
  };

  const runOfflineInspect = async (bundleDir: string) => {
    const trimmedBundle = bundleDir.trim();
    const trimmedTarget = targetDir.trim();
    if (!trimmedTarget) {
      setOfflineInspect(null);
      setOfflineError(t.updates.offlineTargetDirRequired);
      return;
    }
    if (!trimmedBundle) {
      setOfflineInspect(null);
      setOfflineError(null);
      return;
    }
    setInspectingOffline(true);
    setOfflineError(null);
    setOfflineConfirmChecked(false);
    try {
      const res = await api.inspectOfflineEnhancedBundle(
        trimmedBundle,
        trimmedTarget
      );
      setOfflineInspect(res);
    } catch (e) {
      setOfflineInspect(null);
      setOfflineError(formatUpdaterError(e, t));
    } finally {
      setInspectingOffline(false);
    }
  };

  const handleChooseOfflineDir = async () => {
    const selected = await openDialog({
      directory: true,
      multiple: false,
      title: t.updates.offlineDirLabel,
    });
    if (typeof selected === "string" && selected.trim()) {
      setOfflineBundleDir(selected);
      await runOfflineInspect(selected);
    }
  };

  const offlineNeedsConfirmGate = Boolean(
    offlineInspect &&
      (offlineInspect.plan.conflicts.length > 0 ||
        offlineInspect.plan.mode === "first_adoption_needs_confirm")
  );
  const canApplyOffline = Boolean(
    !anyUpdaterBusy &&
      !gameRunning &&
      !offlineChannelBlock &&
      targetPath &&
      offlineBundleDir.trim() &&
      offlineInspect &&
      offlineInspect.readyToApply &&
      !offlineInspect.plan.pendingRecovery &&
      offlineInspect.plan.mode !== "up_to_date" &&
      (!offlineNeedsConfirmGate || offlineConfirmChecked)
  );

  const handleApplyOffline = async () => {
    if (!offlineInspect || !canApplyOffline) return;
    const trimmedDir = targetPath;
    const trimmedBundle = offlineBundleDir.trim();
    const offlineManifest = offlineInspect.manifest;
    setApplyingOffline(true);
    setCancelling(false);
    setOfflineError(null);
    onClearEnhancedProgress();
    try {
      const res = await api.applyOfflineEnhancedBundle({
        bundleDir: trimmedBundle,
        gameDir: trimmedDir,
        allowInPlaceAdopt:
          offlineInspect.plan.mode === "first_adoption_needs_confirm" &&
          offlineConfirmChecked,
        allowModifiedOverwrite:
          offlineInspect.plan.mode === "upgrade" &&
          offlineInspect.plan.conflicts.length > 0 &&
          offlineConfirmChecked,
        customInstanceName: customInstanceName.trim() || null,
        targetInstanceId: matchingInstance?.id ?? null,
        bindEnhancedCore: matchingInstance ? bindEnhancedCore : false,
      });
      setLastApplyResult(res);
      setOfflineConfirmChecked(false);
      setOfflineInspect(null);
      const appliedToActive =
        res.instance.id === activeInstance?.id ||
        (activeInstance != null &&
          normalizeDirPath(trimmedDir) ===
            normalizeDirPath(activeInstance.gameDir));
      if (appliedToActive) {
        const runtimeUpdated =
          res.componentsDownloaded.includes("runtime") ||
          (res.installedState.components.runtime.version ===
            offlineManifest.components.runtime.version &&
            res.installedState.components.runtime.sha256 ===
              offlineManifest.components.runtime.sha256);
        onUpdateAlertPatch({
          gameUpdate: false,
          ...(runtimeUpdated ? { runtimeUpdate: false } : {}),
        });
      }
      await onEnhancedApplied(res);
      await Promise.all([
        refreshDirInspection(trimmedDir),
        refreshInstancesList(),
      ]);
      notify(`${t.updates.offlineAppliedToast}: ${res.appliedTag} (#${res.appliedBuildId})`);
    } catch (e) {
      const msg = formatUpdaterError(e, t);
      setOfflineError(msg);
      notify(msg, true);
    } finally {
      setApplyingOffline(false);
      setCancelling(false);
    }
  };

  const needsConfirmGate = useMemo(() => {
    if (!enhancedPlan) return false;
    return (
      enhancedPlan.conflicts.length > 0 ||
      enhancedPlan.mode === "first_adoption_needs_confirm"
    );
  }, [enhancedPlan]);

  const canApplyEnhanced = useMemo(() => {
    if (
      gameRunning ||
      applyingEnhanced ||
      checkingEnhanced ||
      planningEnhanced ||
      rollingBack ||
      recoveringTx ||
      updatingLauncher
    ) {
      return false;
    }
    if (anyUpdaterBusy || !targetPath || !enhancedCheck || !enhancedPlan) return false;
    if (planDirectory !== normalizeDirPath(targetPath)) return false;
    if (enhancedPlan.launcherTooOld || enhancedPlan.downgradeBlocked) {
      return false;
    }
    if (onlineChannelBlock) return false;
    if (enhancedPlan.pendingRecovery || enhancedPlan.mode === "up_to_date") return false;
    if (mirrorInvalid) return false;
    if (needsConfirmGate && !confirmGateChecked) return false;
    return true;
  }, [
    gameRunning,
    applyingEnhanced,
    checkingEnhanced,
    planningEnhanced,
    rollingBack,
    recoveringTx,
    updatingLauncher,
    targetPath,
    planDirectory,
    anyUpdaterBusy,
    enhancedCheck,
    enhancedPlan,
    onlineChannelBlock,
    mirrorInvalid,
    needsConfirmGate,
    confirmGateChecked,
  ]);

  const handleApplyEnhanced = async () => {
    if (!enhancedCheck || !enhancedPlan || !canApplyEnhanced) return;
    const trimmedDir = targetPath;
    setApplyingEnhanced(true);
    setCancelling(false);
    setRollbackConfirmOpen(false);
    onClearEnhancedProgress();
    try {
      const allowInPlaceAdopt =
        enhancedPlan.mode === "first_adoption_needs_confirm"
          ? confirmGateChecked
          : enhancedPlan.mode === "first_adoption_exact";
      const allowModifiedOverwrite =
        enhancedPlan.conflicts.length > 0 ? confirmGateChecked : false;

      const res = await api.applyEnhancedUpdate({
        gameDir: trimmedDir,
        manifest: enhancedCheck.manifest,
        assetUrls: enhancedCheck.assetUrls,
        allowInPlaceAdopt,
        allowModifiedOverwrite,
        mirrorBaseUrl: trimmedMirror || null,
        customInstanceName: customInstanceName.trim() || null,
        targetInstanceId: matchingInstance?.id ?? null,
        bindEnhancedCore: matchingInstance ? bindEnhancedCore : false,
      });

      setLastApplyResult(res);
      setInstalledState(res.installedState);
      setHasRollback(res.rollbackAvailable);
      setAllInstances(res.launcherData.instances);
      setConfirmGateChecked(false);
      setBindEnhancedCore(false);
      const appliedToActive =
        res.instance.id === activeInstance?.id ||
        (activeInstance != null &&
          normalizeDirPath(trimmedDir) ===
            normalizeDirPath(activeInstance.gameDir));
      if (appliedToActive) {
        const runtimeUpdated =
          res.componentsDownloaded.includes("runtime") ||
          (res.installedState.components.runtime.version ===
            enhancedCheck.manifest.components.runtime.version &&
            res.installedState.components.runtime.sha256 ===
              enhancedCheck.manifest.components.runtime.sha256);
        onUpdateAlertPatch({
          gameUpdate: false,
          ...(runtimeUpdated ? { runtimeUpdate: false } : {}),
        });
      }
      notify(`${t.updates.applyDoneToast} (${res.appliedTag})`);
      runtimeCheckAttemptedKeyRef.current = null;
      await onEnhancedApplied(res);
      await runPlanForDir(trimmedDir, enhancedCheck);
    } catch (e) {
      notify(String(e), true);
    } finally {
      setApplyingEnhanced(false);
      setCancelling(false);
    }
  };

  const syncEnhancedAlertForDir = useCallback(
    async (dir: string, removedState = false) => {
      if (
        !activeInstance ||
        normalizeDirPath(dir) !== normalizeDirPath(activeInstance.gameDir)
      ) {
        return;
      }
      if (removedState) {
        onUpdateAlertPatch({ gameUpdate: false });
        return;
      }
      if (!enhancedCheck) return;
      const restoredState = await api
        .getEnhancedInstallState(dir)
        .catch(() => null);
      onUpdateAlertPatch({
        gameUpdate: hasEnhancedCoreOrDepsUpdate({
          ...enhancedCheck,
          downgradeBlocked: restoredState
            ? restoredState.buildId > enhancedCheck.manifest.buildId
            : false,
          installedState: restoredState,
        }),
      });
    },
    [activeInstance, enhancedCheck, onUpdateAlertPatch]
  );

  const handleRecoverTransaction = async () => {
    const trimmedDir = targetPath;
    if (!trimmedDir || gameRunning || anyUpdaterBusy) return;
    setLastApplyResult(null);
    setRecoveringTx(true);
    setRollbackConfirmOpen(false);
    try {
      const recovered = await api.recoverEnhancedTransaction(trimmedDir);
      notify(
        recovered ? t.updates.recoverTxDoneToast : t.updates.recoverTxNoneToast
      );
      await refreshDirInspection(trimmedDir);
      await syncEnhancedAlertForDir(trimmedDir);
      if (enhancedCheck) {
        await runPlanForDir(trimmedDir, enhancedCheck);
      }
      await onEnhancedRolledBack(trimmedDir);
    } catch (e) {
      notify(String(e), true);
    } finally {
      setRecoveringTx(false);
    }
  };

  const handleCancelUpdater = async () => {
    setCancelling(true);
    try {
      await api.cancelUpdater();
    } catch (e) {
      notify(String(e), true);
    }
  };

  const handleRollback = async () => {
    const trimmedDir = targetPath;
    if (!trimmedDir || gameRunning || anyUpdaterBusy) return;
    setLastApplyResult(null);
    setRollingBack(true);
    setRollbackConfirmOpen(false);
    try {
      const res = await api.rollbackEnhancedUpdate(trimmedDir);
      notify(
        `${t.updates.rollbackDoneToast}${
          res.restoredTag ? ` → ${res.restoredTag}` : ""
        }`
      );
      await refreshDirInspection(trimmedDir);
      runtimeCheckAttemptedKeyRef.current = null;
      await syncEnhancedAlertForDir(trimmedDir, res.removedState);
      if (enhancedCheck) {
        await runPlanForDir(trimmedDir, enhancedCheck);
      }
      await onEnhancedRolledBack(trimmedDir);
    } catch (e) {
      notify(String(e), true);
    } finally {
      setRollingBack(false);
    }
  };

  const handleCheckLauncherUpdate = async () => {
    if (checkingLauncher || anyUpdaterBusy) return;
    setCheckingLauncher(true);
    setLauncherCheck(null);
    onClearLauncherProgress();
    try {
      const res = await api.checkLauncherUpdate(includePrerelease);
      setLauncherCheck(res);
      onUpdateAlertPatch({ launcherUpdate: Boolean(res.updateAvailable) });
    } catch (e) {
      notify(formatUpdaterError(e, t), true);
    } finally {
      setCheckingLauncher(false);
    }
  };

  const handleApplyLauncherUpdate = async () => {
    if (
      !launcherCheck ||
      !launcherCheck.updateAvailable ||
      mirrorInvalid ||
      gameRunning ||
      anyUpdaterBusy
    ) {
      return;
    }
    setUpdatingLauncher(true);
    setCancelling(false);
    onClearLauncherProgress();
    try {
      await api.applyLauncherSelfUpdate({
        manifest: launcherCheck.manifest,
        assetUrl: launcherCheck.assetUrl,
        mirrorBaseUrl: trimmedMirror || null,
      });
    } catch (e) {
      notify(String(e), true);
      setUpdatingLauncher(false);
      setCancelling(false);
    }
  };

  const handleCheckRuntimeUpdate = useCallback(async (forceRefresh = false) => {
    if (checkingRuntimeRef.current || installingRuntimeRef.current) return;
    const keyAtStart = runtimeCheckKeyRef.current;
    const seq = ++runtimeCheckSeqRef.current;
    checkingRuntimeRef.current = true;
    setCheckingRuntime(true);
    setRuntimeCheckError(null);
    setRuntimeResultWarning(null);
    try {
      const res = await api.checkBundledRuntimeStatus(
        activeInstance?.gameDir ?? null,
        activeInstance?.selectedCoreJar ?? null,
        includePrerelease,
        forceRefresh
      );
      if (
        !isMountedRef.current ||
        seq !== runtimeCheckSeqRef.current ||
        keyAtStart !== runtimeCheckKeyRef.current
      ) {
        return;
      }
      setRuntimeStatus(res);
      onUpdateAlertPatch({
        runtimeUpdate: Boolean(
          res.bundledExists && res.updateAvailable && !res.downgradeBlocked
        ),
      });
    } catch (e) {
      if (
        !isMountedRef.current ||
        seq !== runtimeCheckSeqRef.current ||
        keyAtStart !== runtimeCheckKeyRef.current
      ) {
        return;
      }
      const msg = formatUpdaterError(e, t);
      setRuntimeStatus(null);
      setRuntimeCheckError(msg);
      notify(msg, true);
    } finally {
      if (
        isMountedRef.current &&
        seq === runtimeCheckSeqRef.current &&
        keyAtStart === runtimeCheckKeyRef.current
      ) {
        checkingRuntimeRef.current = false;
        setCheckingRuntime(false);
      }
    }
  }, [
    activeInstance?.gameDir,
    activeInstance?.selectedCoreJar,
    includePrerelease,
    notify,
    t,
  ]);

  useEffect(() => {
    runtimeCheckSeqRef.current += 1;
    runtimeCheckAttemptedKeyRef.current = null;
    checkingRuntimeRef.current = false;
    setCheckingRuntime(false);
    setRuntimeStatus(null);
    setRuntimeCheckError(null);
    setRuntimeResultWarning(null);
  }, [runtimeCheckKey]);

  useEffect(() => {
    if (
      section === "runtime" &&
      runtimeCheckAttemptedKeyRef.current !== runtimeCheckKey
    ) {
      runtimeCheckAttemptedKeyRef.current = runtimeCheckKey;
      void handleCheckRuntimeUpdate();
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [section, runtimeCheckKey]);

  const handleInstallOrUpdateRuntime = async () => {
    if (
      !runtimeStatus ||
      runtimeStatus.downgradeBlocked ||
      anyUpdaterBusy ||
      gameRunning ||
      mirrorInvalid
    ) {
      return;
    }
    setInstallingRuntime(true);
    setCancelling(false);
    setRuntimeResultWarning(null);
    onClearRuntimeProgress();
    try {
      const res = await api.installBundledRuntime({
        gameDir: activeInstance?.gameDir ?? null,
        selectedCoreJar: activeInstance?.selectedCoreJar ?? null,
        manifest: runtimeStatus.manifest,
        runtimeAssetUrl: runtimeStatus.runtimeAssetUrl,
        mirrorBaseUrl: trimmedMirror || null,
        allowUpdateExisting: true,
      });
      onClearRuntimeProgress();

      const rawInstalledVer = res.installedRuntime?.version?.trim();
      const installedJavaVer =
        rawInstalledVer && rawInstalledVer.toLowerCase() !== "unknown"
          ? rawInstalledVer
          : null;

      const compatibilityWarning = !res.compatibleWithPlay
        ? res.playIncompatibilityReason || t.runtime.bundledIncompatibleWarn
        : !res.compatibleWithConfig && res.configIncompatibilityReason
        ? res.configIncompatibilityReason
        : null;
      const optimisticStatus: BundledRuntimeStatusResult = {
        ...runtimeStatus,
        bundledExists: true,
        bundledHomeDir: res.runtimeDir || runtimeStatus.bundledHomeDir,
        installTargetDir: res.runtimeDir || runtimeStatus.installTargetDir,
        installedRuntimeVersion: installedJavaVer,
        updateAvailable: false,
        downgradeBlocked: false,
        installedBuildId: runtimeStatus.latestBuildId,
        targetCoreCompatibilityWarning: compatibilityWarning,
      };
      setRuntimeStatus(optimisticStatus);
      setRuntimeCheckError(null);
      onUpdateAlertPatch({ runtimeUpdate: false });

      const displayJavaVer =
        installedJavaVer ?? String(runtimeStatus.expectedJavaMajor);
      if (!res.compatibleWithPlay) {
        const reason =
          res.playIncompatibilityReason || t.runtime.bundledIncompatibleWarn;
        setRuntimeResultWarning(reason);
        notify(reason, true);
      } else if (
        !res.compatibleWithConfig &&
        res.configIncompatibilityReason
      ) {
        setRuntimeResultWarning(res.configIncompatibilityReason);
        notify(
          `${t.updates.runtimeInstallDoneToast} (${res.tag} · Java ${displayJavaVer})`
        );
      } else {
        notify(
          `${t.updates.runtimeInstallDoneToast} (${res.tag} · Java ${displayJavaVer})`
        );
      }

      window.dispatchEvent(new Event("raja:bundled-runtime-updated"));
      try {
        await onRuntimeUpdated();
      } catch {
        // Keep optimistic installed state even if instance rescan fails
      }

      try {
        const fresh = await api.checkBundledRuntimeStatus(
          activeInstance?.gameDir ?? null,
          activeInstance?.selectedCoreJar ?? null,
          includePrerelease
        );
        if (!isMountedRef.current) return;
        setRuntimeStatus(fresh);
        setRuntimeCheckError(null);
        onUpdateAlertPatch({
          runtimeUpdate: Boolean(
            fresh.bundledExists && fresh.updateAvailable && !fresh.downgradeBlocked
          ),
        });
      } catch (refreshErr) {
        if (!isMountedRef.current) return;
        setRuntimeStatus(optimisticStatus);
        setRuntimeCheckError(
          `${t.updates.runtimeInstalledOnlineCheckFailed} (${formatUpdaterError(refreshErr, t)})`
        );
      }
    } catch (e) {
      notify(String(e), true);
    } finally {
      setInstallingRuntime(false);
      setCancelling(false);
    }
  };

  const reasons: Record<string, string> = {
    existing_path_is_not_file: c.dirConflict,
    existing_untracked_differs: c.localFile,
    locally_modified_managed_file: c.modified,
    locally_modified_before_delete: c.modified,
  };
  const planModeMeta = enhancedPlan
    ? getPlanModeMeta(
        enhancedPlan.mode,
        t,
        isStaleCacheFeed(enhancedCheck?.releaseFeed)
      )
    : null;

  return (
    <div className="desk-updates h-full overflow-y-auto">
      <div className="max-w-[920px] mx-auto px-6 py-5 space-y-6">
        <PageHeader title={t.updates.title} subtitle={t.updates.subtitle} />
        <div className="channel-switch" role="group" aria-label={t.nav.updates}>
          <button type="button" onClick={() => onSectionChange("game")} disabled={anyUpdaterBusy}
            aria-pressed={section === "game"}>
            <DownloadCloud size={16}/>{c.gameUpdate}
            {updateAlert.gameUpdate && (
              <span className="tab-alert is-danger" title={t.updates.alertTabAvailable} aria-label={t.updates.alertTabAvailable} role="status">!</span>
            )}
          </button>
          <button type="button" onClick={() => onSectionChange("launcher")} disabled={anyUpdaterBusy}
            aria-pressed={section === "launcher"}>
            <RefreshCw size={16}/>{c.appUpdate}
            {updateAlert.launcherUpdate && (
              <span className="tab-alert is-danger" title={t.updates.alertTabAvailable} aria-label={t.updates.alertTabAvailable} role="status">!</span>
            )}
          </button>
          <button type="button" onClick={() => onSectionChange("runtime")} disabled={anyUpdaterBusy}
            aria-pressed={section === "runtime"}>
            <Cpu size={16}/>{c.runtimeUpdate}
            {updateAlert.runtimeUpdate && (
              <span className="tab-alert is-warn" title={t.updates.alertTabAvailable} aria-label={t.updates.alertTabAvailable} role="status">!</span>
            )}
          </button>
          <button type="button" onClick={() => onSectionChange("mods")} disabled={anyUpdaterBusy}
            aria-pressed={section === "mods"}>
            <Puzzle size={16}/>{c.modUpdate}
          </button>
        </div>

        {/* =====================================================================
            SECTION A: beatoraja Enhanced Online Installer & Incremental Updater
           ===================================================================== */}
        <section hidden={section !== "game"} className="space-y-3">
          <SectionTitle
            right={
              <span className="text-[11px] font-mono text-[var(--text-tertiary)]">
                {t.updates.enhancedRepoHint}
              </span>
            }
          >
            {t.updates.enhancedSection}
          </SectionTitle>

          {/* Target Directory Picker Card */}
          <div className="surface-card p-4 space-y-3">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <label htmlFor="update-folder" className="text-[12px] font-medium text-[var(--text-secondary)]">
                {t.updates.targetDirLabel}
              </label>
              {activeInstance &&
                targetDir.trim().toLowerCase() !==
                  activeInstance.gameDir.trim().toLowerCase() && (
                  <button
                    type="button"
                    disabled={anyUpdaterBusy}
                    onClick={handleUseActiveInstance}
                    className="text-[11px] font-medium text-[var(--accent-text)] hover:underline disabled:opacity-40"
                  >
                    {t.updates.useActiveInstance} ({activeInstance.name})
                  </button>
                )}
            </div>

            <div className="flex flex-wrap items-center gap-2">
              <input
                type="text"
                id="update-folder"
                value={targetDir}
                disabled={anyUpdaterBusy}
                onChange={(e) => {
                  manualDirEditedRef.current = true;
                  setTargetDir(e.target.value);
                  setLastApplyResult(null);
                  setEnhancedPlan(null);
                  setConfirmGateChecked(false);
                  setRollbackConfirmOpen(false);
                  setOfflineInspect(null);
                  setOfflineConfirmChecked(false);
                  setOfflineError(null);
                }}
                placeholder={t.updates.targetDirPlaceholder}
                className="fluent-input flex-1 min-w-[240px] h-9 px-3 text-[12px] font-mono disabled:opacity-60"
              />
              <button
                type="button"
                disabled={anyUpdaterBusy}
                onClick={handleChooseFolder}
                className="fluent-btn-secondary h-9 px-3.5 rounded-[6px] text-[12px] font-medium flex items-center gap-1.5 shrink-0 disabled:opacity-40"
              >
                <FolderOpen className="w-3.5 h-3.5 text-[var(--accent)]" />
                {t.updates.chooseNewFolder}
              </button>
            </div>

            {/* Directory Installed State */}
            <div className="rounded-[8px] border border-[var(--border-subtle)] bg-[var(--bg-surface-subtle)] px-3.5 py-2.5">
              <div className="flex items-center justify-between gap-2 mb-1.5">
                <span className="text-[11px] font-semibold uppercase tracking-[0.04em] text-[var(--text-tertiary)]">
                  {t.updates.installedStateTitle}
                </span>
                {loadingDirInfo && (
                  <Loader2 className="w-3.5 h-3.5 text-[var(--text-tertiary)] animate-spin" />
                )}
              </div>

              {!targetDir.trim() ? (
                <div className="text-[12px] text-[var(--text-tertiary)]">
                  {t.updates.noDirSelected}
                </div>
              ) : installedState ? (
                <div className="space-y-2">
                  <div className="flex flex-wrap items-center gap-2 text-[12px]">
                    <Badge tone="success">
                      <PackageCheck className="w-3 h-3" />
                      {installedState.tag}
                    </Badge>
                    <Badge tone="neutral">
                      {t.updates.installedBuild} #{installedState.buildId}
                    </Badge>
                    <Badge tone="neutral">
                      {t.updates.installedGameVer}: {installedState.gameVersion}
                    </Badge>
                    <span className="text-[11px] font-mono text-[var(--text-tertiary)]">
                      {shortSha(installedState.commitSha, 7)}
                    </span>
                    <span className="text-[11px] text-[var(--text-tertiary)] ml-auto">
                      {t.updates.installedAt}: {installedState.installedAt}
                    </span>
                  </div>
                  <div className="grid grid-cols-1 sm:grid-cols-3 gap-2 text-[11px]">
                    <div className="rounded-[6px] bg-[var(--bg-surface)] border border-[var(--border-subtle)] px-2.5 py-1.5 flex items-center justify-between gap-2">
                      <span className="text-[var(--text-tertiary)]">
                        {t.updates.componentCore}
                      </span>
                      <span className="font-mono text-[var(--text-primary)] truncate">
                        {installedState.components.core.version}
                      </span>
                    </div>
                    <div className="rounded-[6px] bg-[var(--bg-surface)] border border-[var(--border-subtle)] px-2.5 py-1.5 flex items-center justify-between gap-2">
                      <span className="text-[var(--text-tertiary)]">
                        {t.updates.componentDeps}
                      </span>
                      <span className="font-mono text-[var(--text-primary)] truncate">
                        {installedState.components.deps.version}
                      </span>
                    </div>
                    <div className="rounded-[6px] bg-[var(--bg-surface)] border border-[var(--border-subtle)] px-2.5 py-1.5 flex items-center justify-between gap-2">
                      <span className="text-[var(--text-tertiary)]">
                        {t.updates.componentRuntime}
                      </span>
                      <span className="font-mono text-[var(--text-primary)] truncate">
                        {installedState.components.runtime.version}
                      </span>
                    </div>
                  </div>
                </div>
              ) : (
                <div className="text-[12px] text-[var(--text-secondary)]">
                  {t.updates.unmanagedDir}
                </div>
              )}

              {matchingInstance && (
                <div className="mt-2.5 pt-2.5 border-t border-[var(--border-subtle)] flex flex-wrap items-center justify-between gap-2 text-[12px]">
                  <span className="text-[var(--text-secondary)] font-medium">
                    {t.updates.updateChannelLabel}
                  </span>
                  <select
                    aria-label={t.updates.updateChannelLabel}
                    value={instanceChannel}
                    disabled={anyUpdaterBusy || savingChannel || gameRunning}
                    onChange={(e) =>
                      void handleUpdateChannelChange(
                        e.target.value as InstanceUpdateChannel
                      )
                    }
                    className="fluent-input h-8 px-2.5 rounded-[6px] text-[12px] min-w-[220px] disabled:opacity-50"
                  >
                    <option value="auto">{t.updates.updateChannelAuto}</option>
                    <option value="enhanced">
                      {t.updates.updateChannelEnhanced}
                    </option>
                    <option value="enhanced_dev">
                      {t.updates.updateChannelEnhancedDev}
                    </option>
                    <option value="unmanaged">
                      {t.updates.updateChannelUnmanaged}
                    </option>
                  </select>
                </div>
              )}
            </div>

            {/* Instance update channel protection block */}
            {onlineChannelBlock && (
              <div className="rounded-[8px] border border-[var(--danger-border)] bg-[var(--danger-bg)] text-[var(--danger-text)] px-3.5 py-2.5 text-[12px] flex items-center gap-2">
                <ShieldAlert className="w-4 h-4 shrink-0" />
                <span>{onlineChannelBlock}</span>
              </div>
            )}

            {/* Game running block warning */}
            {gameRunning && (
              <div className="rounded-[8px] border border-[var(--warn-border)] bg-[var(--warn-bg)] text-[var(--warn-text)] px-3 py-2 text-[12px] flex items-center gap-2">
                <AlertTriangle className="w-4 h-4 shrink-0" />
                <span>{t.updates.gameRunningWarn}</span>
              </div>
            )}

            {/* Primary Action Bar */}
            <div className="flex flex-wrap items-center gap-2 pt-0.5">
              <button
                type="button"
                disabled={anyUpdaterBusy}
                onClick={handleCheckEnhanced}
                className="fluent-btn-secondary h-9 px-3.5 rounded-[7px] text-[12px] font-medium flex items-center gap-1.5 disabled:opacity-40"
              >
                <RefreshCw
                  className={`w-3.5 h-3.5 ${
                    checkingEnhanced || planningEnhanced ? "animate-spin" : ""
                  }`}
                />
                {checkingEnhanced ? t.updates.checking : t.updates.checkRelease}
              </button>

              <button
                type="button"
                disabled={!canApplyEnhanced}
                onClick={handleApplyEnhanced}
                className="fluent-btn-primary h-9 px-4 rounded-[7px] text-[12px] font-medium flex items-center gap-1.5 disabled:opacity-40"
              >
                {applyingEnhanced ? (
                  <Loader2 className="w-3.5 h-3.5 animate-spin" />
                ) : (
                  <DownloadCloud className="w-3.5 h-3.5" />
                )}
                {applyingEnhanced ? t.updates.applying : t.updates.installApply}
              </button>

              {applyingEnhanced && (
                <button
                  type="button"
                  disabled={cancelling}
                  onClick={handleCancelUpdater}
                  className="h-9 px-3 rounded-[7px] border border-[var(--danger-border)] bg-[var(--danger-bg)] text-[var(--danger-text)] text-[12px] font-medium flex items-center gap-1.5 disabled:opacity-50"
                >
                  <XCircle className="w-3.5 h-3.5" />
                  {cancelling ? t.updates.cancelling : t.updates.cancelAction}
                </button>
              )}

              {hasRollback && targetDir.trim() && (
                <button
                  type="button"
                  disabled={anyUpdaterBusy || gameRunning}
                  onClick={() => setRollbackConfirmOpen((v) => !v)}
                  className="fluent-btn-secondary h-9 px-3 rounded-[7px] text-[12px] font-medium flex items-center gap-1.5 ml-auto disabled:opacity-40"
                >
                  <RotateCcw className="w-3.5 h-3.5 text-[var(--warn-text)]" />
                  {t.updates.rollbackBtn}
                </button>
              )}
            </div>

            {/* Inline Rollback Confirmation */}
            {rollbackConfirmOpen && (
              <div className="rounded-[8px] border border-[var(--warn-border)] bg-[var(--warn-bg)] px-3.5 py-2.5 flex flex-wrap items-center justify-between gap-2 text-[12px]">
                <span className="text-[var(--warn-text)] font-medium flex items-center gap-2">
                  <History className="w-4 h-4 shrink-0" />
                  {t.updates.rollbackConfirmPrompt}
                </span>
                <div className="flex items-center gap-2">
                  <button
                    type="button"
                    disabled={anyUpdaterBusy}
                    onClick={() => setRollbackConfirmOpen(false)}
                    className="fluent-btn-secondary h-7 px-2.5 rounded-[6px] text-[11px] font-medium disabled:opacity-40"
                  >
                    {t.updates.cancelAction}
                  </button>
                  <button
                    type="button"
                    disabled={anyUpdaterBusy || gameRunning}
                    onClick={handleRollback}
                    className="h-7 px-3 rounded-[6px] border border-[var(--danger-border)] bg-[var(--danger-bg)] text-[var(--danger-text)] text-[11px] font-medium disabled:opacity-40"
                  >
                    {t.updates.rollbackConfirmYes}
                  </button>
                </div>
              </div>
            )}

            {/* Enhanced Progress Bar */}
            <ProgressPanel
              progress={enhancedProgress}
              stageLabel={t.updates.progressStage}
              active={applyingEnhanced}
            />

            {/* Apply Completed Banner */}
            {lastApplyResult && !anyUpdaterBusy && (
              <div className="rounded-[8px] border border-[var(--success-border)] bg-[var(--success-bg)] px-3.5 py-2.5 flex flex-wrap items-center justify-between gap-2 text-[12px]">
                <div className="flex items-center gap-2 text-[var(--success-text)] font-medium">
                  <CheckCircle2 className="w-4 h-4 shrink-0" />
                  <span>
                    {t.updates.applyDoneToast}: {lastApplyResult.appliedTag} (#
                    {lastApplyResult.appliedBuildId}) ·{" "}
                    {lastApplyResult.filesWritten} {t.updates.filesReplace}/
                    {t.updates.filesCreate}
                  </span>
                </div>
                {onGoToPlay && (
                  <button
                    type="button"
                    onClick={onGoToPlay}
                    className="fluent-btn-secondary h-7 px-2.5 rounded-[6px] text-[11px] font-medium flex items-center gap-1"
                  >
                    {t.updates.goToPlay}
                    <ArrowRight className="w-3 h-3" />
                  </button>
                )}
              </div>
            )}
          </div>

          {/* Preflight Summary & Conflict Gate */}
          {enhancedCheck && (
            <div className="surface-card p-4 space-y-3.5">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <div className="flex flex-wrap items-center gap-2">
                  <span className="text-[13px] font-semibold text-[var(--text-primary)]">
                    {t.updates.latestReleaseTitle}
                  </span>
                  <Badge tone="accent">{enhancedCheck.manifest.tag}</Badge>
                  <Badge tone="neutral">
                    {t.updates.installedBuild} #{enhancedCheck.manifest.buildId}
                  </Badge>
                  <Badge tone="neutral">
                    {enhancedCheck.manifest.gameVersion}
                  </Badge>
                  {planModeMeta && (
                    <Badge tone={planModeMeta.tone}>{planModeMeta.label}</Badge>
                  )}
                </div>

                {enhancedCheck.releaseHtmlUrl && (
                  <button
                    type="button"
                    onClick={() => openUrl(enhancedCheck.releaseHtmlUrl)}
                    className="fluent-btn-secondary h-7 px-2.5 rounded-[6px] text-[11px] font-medium flex items-center gap-1"
                  >
                    <ExternalLink className="w-3 h-3" />
                    {t.updates.openReleasePage}
                  </button>
                )}
              </div>

              {/* Blocking version / downgrade checks */}
              <ReleaseFeedNotices feed={enhancedCheck.releaseFeed} t={t} />
              {(enhancedPlan?.launcherTooOld || enhancedCheck.launcherTooOld) && (
                <div className="rounded-[8px] border border-[var(--danger-border)] bg-[var(--danger-bg)] text-[var(--danger-text)] px-3.5 py-2.5 text-[12px] flex items-center gap-2">
                  <ShieldAlert className="w-4 h-4 shrink-0" />
                  <span>
                    {t.updates.launcherTooOldWarn} (v
                    {enhancedPlan?.currentLauncherVersion ??
                      enhancedCheck.currentLauncherVersion}{" "}
                    &lt; min v{enhancedCheck.manifest.minLauncherVersion})
                  </span>
                </div>
              )}

              {(enhancedPlan?.downgradeBlocked ||
                enhancedCheck.downgradeBlocked) && (
                <div className="rounded-[8px] border border-[var(--danger-border)] bg-[var(--danger-bg)] text-[var(--danger-text)] px-3.5 py-2.5 text-[12px] flex items-center gap-2">
                  <ShieldAlert className="w-4 h-4 shrink-0" />
                  <span>
                    {t.updates.downgradeBlockedWarn} (
                    {enhancedPlan?.installedBuildId ??
                      enhancedCheck.installedState?.buildId}{" "}
                    → {enhancedCheck.manifest.buildId})
                  </span>
                </div>
              )}

              {enhancedPlan?.pendingRecovery && (
                <div className="rounded-[8px] border border-[var(--warn-border)] bg-[var(--warn-bg)] px-3.5 py-3 flex flex-wrap items-center justify-between gap-3 text-[12px]">
                  <div className="space-y-1 min-w-0 flex-1">
                    <div className="font-semibold text-[var(--warn-text)] flex items-center gap-1.5">
                      <AlertTriangle className="w-4 h-4 shrink-0" />
                      <span>{t.updates.pendingRecoveryTitle}</span>
                    </div>
                    <p className="text-[var(--text-secondary)] leading-relaxed">
                      {t.updates.pendingRecoveryDesc}
                    </p>
                  </div>
                  <button
                    type="button"
                    disabled={anyUpdaterBusy || gameRunning}
                    onClick={handleRecoverTransaction}
                    className="fluent-btn-secondary h-8 px-3 rounded-[6px] text-[12px] font-medium flex items-center gap-1.5 shrink-0 disabled:opacity-40"
                  >
                    {recoveringTx ? (
                      <Loader2 className="w-3.5 h-3.5 animate-spin" />
                    ) : (
                      <RotateCcw className="w-3.5 h-3.5 text-[var(--warn-text)]" />
                    )}
                    {recoveringTx
                      ? t.updates.recoveringTxBtn
                      : t.updates.recoverTxBtn}
                  </button>
                </div>
              )}

              {enhancedPlan && (
                <div className="space-y-3">
                  {/* Components & Download size */}
                  <div className="grid grid-cols-1 sm:grid-cols-2 gap-2.5 text-[12px]">
                    <div className="rounded-[8px] border border-[var(--border-subtle)] bg-[var(--bg-surface-subtle)] px-3 py-2 flex items-center justify-between gap-2">
                      <span className="text-[var(--text-secondary)]">
                        {t.updates.componentsToDownload}
                      </span>
                      <div className="flex flex-wrap items-center gap-1">
                        {enhancedPlan.componentsToDownload.length === 0 ? (
                          <span className="text-[var(--text-tertiary)] text-[11px]">
                            {t.updates.noneToDownload}
                          </span>
                        ) : (
                          enhancedPlan.componentsToDownload.map((comp) => (
                            <Badge key={comp} tone="accent">
                              {comp}
                            </Badge>
                          ))
                        )}
                      </div>
                    </div>

                    <div className="rounded-[8px] border border-[var(--border-subtle)] bg-[var(--bg-surface-subtle)] px-3 py-2 flex items-center justify-between gap-2">
                      <span className="text-[var(--text-secondary)]">
                        {t.updates.downloadSize}
                      </span>
                      <span className="font-mono font-semibold text-[var(--text-primary)] tabular-nums">
                        {formatBytes(enhancedPlan.totalDownloadBytes)}
                      </span>
                    </div>
                  </div>

                  {/* File counts */}
                  <div className="grid grid-cols-2 sm:grid-cols-5 gap-2 text-[11px]">
                    <div className="rounded-[6px] border border-[var(--border-subtle)] bg-[var(--bg-surface-subtle)] px-2.5 py-1.5 flex items-center justify-between">
                      <span className="text-[var(--text-tertiary)]">
                        {t.updates.filesReplace}
                      </span>
                      <span className="font-mono font-semibold text-[var(--text-primary)] tabular-nums">
                        {enhancedPlan.filesToReplace.length}
                      </span>
                    </div>
                    <div className="rounded-[6px] border border-[var(--border-subtle)] bg-[var(--bg-surface-subtle)] px-2.5 py-1.5 flex items-center justify-between">
                      <span className="text-[var(--text-tertiary)]">
                        {t.updates.filesCreate}
                      </span>
                      <span className="font-mono font-semibold text-[var(--text-primary)] tabular-nums">
                        {enhancedPlan.filesToCreate.length}
                      </span>
                    </div>
                    <div className="rounded-[6px] border border-[var(--border-subtle)] bg-[var(--bg-surface-subtle)] px-2.5 py-1.5 flex items-center justify-between">
                      <span className="text-[var(--text-tertiary)]">
                        {t.updates.filesDelete}
                      </span>
                      <span className="font-mono font-semibold text-[var(--text-primary)] tabular-nums">
                        {enhancedPlan.filesToDelete.length}
                      </span>
                    </div>
                    <div className="rounded-[6px] border border-[var(--border-subtle)] bg-[var(--bg-surface-subtle)] px-2.5 py-1.5 flex items-center justify-between">
                      <span className="text-[var(--text-tertiary)]">
                        {t.updates.seedsCreate}
                      </span>
                      <span className="font-mono font-semibold text-[var(--text-primary)] tabular-nums">
                        {enhancedPlan.seedFilesToCreate.length}
                      </span>
                    </div>
                    <div className="rounded-[6px] border border-[var(--border-subtle)] bg-[var(--bg-surface-subtle)] px-2.5 py-1.5 flex items-center justify-between">
                      <span className="text-[var(--text-tertiary)]">
                        {t.updates.seedsPreserved}
                      </span>
                      <span className="font-mono font-semibold text-[var(--text-primary)] tabular-nums">
                        {enhancedPlan.seedFilesPreserved.length}
                      </span>
                    </div>
                  </div>

                  {/* Preserved legacy core JARs */}
                  {enhancedPlan.preservedLegacyCores.length > 0 && (
                    <div className="rounded-[8px] border border-[var(--border-subtle)] bg-[var(--bg-surface-subtle)] px-3 py-2 flex flex-wrap items-center gap-1.5 text-[11px]">
                      <span className="text-[var(--text-secondary)] font-medium mr-1">
                        {t.updates.legacyCoresTitle}:
                      </span>
                      {enhancedPlan.preservedLegacyCores.map((jar) => (
                        <Badge key={jar} tone="neutral" className="font-mono">
                          {jar}
                        </Badge>
                      ))}
                    </div>
                  )}

                  {/* Existing Matching Instance Core Binding Opt-In */}
                  {matchingInstance && showBindCoreOptIn && (
                    <div className="rounded-[8px] border border-[var(--border-default)] bg-[var(--bg-surface-subtle)] p-3.5 space-y-2.5 text-[12px]">
                      <div className="flex flex-wrap items-center justify-between gap-2">
                        <div className="flex flex-wrap items-center gap-2">
                          <span className="font-semibold text-[var(--text-primary)]">
                            {t.updates.existingInstanceTitle}:
                          </span>
                          <Badge tone="neutral">{matchingInstance.name}</Badge>
                          {hasCustomRuntime && (
                            <Badge tone="warn">
                              {t.updates.runtimeModeCustomLabel}
                            </Badge>
                          )}
                        </div>
                        <span className="text-[11px] text-[var(--text-tertiary)] font-mono">
                          {t.updates.existingInstanceCurrentCore}:{" "}
                          {matchingInstance.selectedCoreJar || "—"}
                        </span>
                      </div>

                      <p className="text-[11.5px] text-[var(--text-secondary)] leading-relaxed">
                        {t.updates.existingInstanceCustomRuntimeHint}
                      </p>

                      <label className="flex items-start gap-2.5 text-[12px] text-[var(--text-primary)] select-none cursor-pointer">
                        <input
                          type="checkbox"
                          checked={bindEnhancedCore}
                          disabled={
                            anyUpdaterBusy || enhancedPlan.mode === "up_to_date"
                          }
                          onChange={(e) =>
                            setBindEnhancedCore(e.target.checked)
                          }
                          className="mt-0.5 accent-[var(--accent)]"
                        />
                        <span className="leading-snug">
                          {t.updates.bindEnhancedCoreLabel} (
                          <code className="font-mono text-[11px] px-1 py-0.5 rounded bg-[var(--bg-surface)] border border-[var(--border-subtle)]">
                            {targetCoreJarPath}
                          </code>
                          )
                        </span>
                      </label>
                    </div>
                  )}

                  {/* Conflict / First-Time Adoption Gate */}
                  {enhancedPlan.looksLikeBetaOrCustomDir && (
                    <div className="rounded-[8px] border border-[var(--danger-border)] bg-[var(--danger-bg)] text-[var(--danger-text)] px-3.5 py-2.5 space-y-1 text-[12px]">
                      <div className="font-semibold flex items-center gap-1.5">
                        <ShieldAlert className="w-4 h-4 shrink-0" />
                        <span>{t.updates.betaOrCustomDirWarnTitle}</span>
                      </div>
                      <p className="leading-relaxed opacity-90">
                        {t.updates.betaOrCustomDirWarnDesc}
                      </p>
                    </div>
                  )}

                  {needsConfirmGate && (
                    <div className="rounded-[8px] border border-[var(--warn-border)] bg-[var(--warn-bg)]/70 p-3.5 space-y-3">
                      <div className="flex flex-wrap items-start justify-between gap-2">
                        <div className="space-y-1">
                          <div className="text-[12px] font-semibold text-[var(--warn-text)] flex items-center gap-1.5">
                            <AlertTriangle className="w-4 h-4 shrink-0" />
                            <span>
                              {t.updates.conflictGateTitle} (
                              {enhancedPlan.conflicts.length})
                            </span>
                          </div>
                          <p className="text-[12px] text-[var(--text-secondary)] leading-relaxed">
                            {t.updates.conflictGateDesc}
                          </p>
                        </div>
                        <button
                          type="button"
                          disabled={anyUpdaterBusy}
                          onClick={handleChooseFolder}
                          className="fluent-btn-secondary h-7 px-2.5 rounded-[6px] text-[11px] font-medium flex items-center gap-1 shrink-0 disabled:opacity-40"
                        >
                          <FolderOpen className="w-3 h-3 text-[var(--accent)]" />
                          {t.updates.chooseNewFolder}
                        </button>
                      </div>

                      {enhancedPlan.conflicts.length > 0 && (
                        <div className="max-h-44 overflow-y-auto rounded-[6px] border border-[var(--border-default)] bg-[var(--bg-surface)] divide-y divide-[var(--border-subtle)] text-[11px]">
                          <div className="grid grid-cols-12 gap-2 px-2.5 py-1.5 font-semibold text-[var(--text-tertiary)] bg-[var(--bg-surface-subtle)] sticky top-0">
                            <span className="col-span-5">
                              {t.updates.conflictColPath}
                            </span>
                            <span className="col-span-3">
                              {t.updates.conflictColReason}
                            </span>
                            <span className="col-span-2">
                              {t.updates.conflictColLocal}
                            </span>
                            <span className="col-span-2">
                              {t.updates.conflictColTarget}
                            </span>
                          </div>
                          {enhancedPlan.conflicts.map((c) => (
                            <div
                              key={`${c.path}:${c.reason}`}
                              className="grid grid-cols-12 gap-2 px-2.5 py-1.5 items-center font-mono"
                            >
                              <span
                                className="col-span-5 text-[var(--text-primary)] truncate"
                                title={c.path}
                              >
                                {c.path}
                              </span>
                              <span
                                className="col-span-3 text-[var(--warn-text)] truncate font-sans"
                                title={c.reason}
                              >
                                {reasons[c.reason] || c.reason}
                              </span>
                              <span
                                className="col-span-2 text-[var(--text-tertiary)] truncate"
                                title={c.localSha256 ?? ""}
                              >
                                {shortSha(c.localSha256)}
                              </span>
                              <span
                                className="col-span-2 text-[var(--text-secondary)] truncate"
                                title={c.targetSha256 ?? ""}
                              >
                                {shortSha(c.targetSha256)}
                              </span>
                            </div>
                          ))}
                        </div>
                      )}

                      <label className="flex items-start gap-2.5 text-[12px] text-[var(--text-primary)] select-none">
                        <input
                          type="checkbox"
                          checked={confirmGateChecked}
                          disabled={anyUpdaterBusy}
                          onChange={(e) =>
                            setConfirmGateChecked(e.target.checked)
                          }
                          className="mt-0.5 accent-[var(--accent)]"
                        />
                        <span className="leading-snug">
                          {t.updates.confirmGateLabel}
                        </span>
                      </label>
                    </div>
                  )}
                </div>
              )}

              {/* Release Notes */}
              {(enhancedCheck.releaseNotes || enhancedCheck.manifest.notes) && (
                <div className="space-y-1">
                  <div className="text-[11px] font-semibold uppercase tracking-[0.04em] text-[var(--text-tertiary)]">
                    {t.updates.releaseNotesLabel}
                  </div>
                  <pre className="rounded-[8px] border border-[var(--border-subtle)] bg-[var(--bg-surface-subtle)] p-3 text-[11.5px] text-[var(--text-secondary)] whitespace-pre-wrap max-h-40 overflow-y-auto font-sans leading-relaxed">
                    {enhancedCheck.releaseNotes || enhancedCheck.manifest.notes}
                  </pre>
                </div>
              )}
            </div>
          )}

          <ExpanderCard
            icon={<PackageCheck className="w-4 h-4" />}
            title={t.updates.offlineTitle}
            subtitle={t.updates.offlineSubtitle}
            open={offlineOpen}
            onToggle={() => setOfflineOpen((v) => !v)}
          >
            <div className="space-y-3">
              <p className="text-[11.5px] text-[var(--text-secondary)] leading-relaxed">
                {t.updates.offlineHint}
              </p>

              <div className="flex flex-wrap items-center gap-2">
                <input
                  type="text"
                  value={offlineBundleDir}
                  disabled={anyUpdaterBusy}
                  onChange={(e) => {
                    setOfflineBundleDir(e.target.value);
                    setOfflineInspect(null);
                    setOfflineError(null);
                    setOfflineConfirmChecked(false);
                  }}
                  placeholder={t.updates.offlineDirPlaceholder}
                  className="fluent-input flex-1 min-w-[220px] h-8 px-2.5 text-[12px] font-mono disabled:opacity-60"
                />
                <button
                  type="button"
                  disabled={anyUpdaterBusy}
                  onClick={handleChooseOfflineDir}
                  className="fluent-btn-secondary h-8 px-3 rounded-[6px] text-[12px] font-medium flex items-center gap-1.5 shrink-0 disabled:opacity-40"
                >
                  <FolderOpen className="w-3.5 h-3.5 text-[var(--accent)]" />
                  {t.updates.offlineChooseBtn}
                </button>
                <button
                  type="button"
                  disabled={anyUpdaterBusy || !offlineBundleDir.trim()}
                  onClick={() => void runOfflineInspect(offlineBundleDir)}
                  className="fluent-btn-secondary h-8 px-3 rounded-[6px] text-[12px] font-medium flex items-center gap-1.5 shrink-0 disabled:opacity-40"
                >
                  <RefreshCw
                    className={`w-3.5 h-3.5 ${
                      inspectingOffline ? "animate-spin" : ""
                    }`}
                  />
                  {inspectingOffline
                    ? t.updates.offlineInspecting
                    : t.updates.offlineInspectBtn}
                </button>
              </div>

              {offlineError && (
                <div className="rounded-[8px] border border-[var(--danger-border)] bg-[var(--danger-bg)] text-[var(--danger-text)] px-3 py-2 text-[12px]">
                  {offlineError}
                </div>
              )}

              {offlineInspect && (
                <div className="rounded-[8px] border border-[var(--border-subtle)] bg-[var(--bg-surface-subtle)] p-3 space-y-2.5">
                  <div className="flex flex-wrap items-center gap-2 text-[12px]">
                    {(() => {
                      const tone: BadgeTone = offlineChannelBlock
                        ? "danger"
                        : offlineInspect.plan.pendingRecovery
                        ? "warn"
                        : offlineInspect.plan.mode === "up_to_date"
                        ? "neutral"
                        : offlineInspect.readyToApply
                        ? "success"
                        : "warn";
                      const label = offlineChannelBlock
                        ? t.updates.offlineIncompleteBadge
                        : offlineInspect.plan.pendingRecovery
                        ? t.updates.pendingRecoveryTitle
                        : offlineInspect.plan.mode === "up_to_date"
                        ? t.updates.modeUpToDate
                        : offlineInspect.readyToApply
                        ? t.updates.offlineReadyBadge
                        : t.updates.offlineIncompleteBadge;
                      const showCheck =
                        !offlineChannelBlock &&
                        !offlineInspect.plan.pendingRecovery &&
                        (offlineInspect.plan.mode === "up_to_date" ||
                          offlineInspect.readyToApply);
                      return (
                        <Badge tone={tone}>
                          {showCheck ? (
                            <CheckCircle2 className="w-3 h-3" />
                          ) : (
                            <AlertTriangle className="w-3 h-3" />
                          )}
                          {label}
                        </Badge>
                      );
                    })()}
                    <Badge tone="neutral" className="font-mono">
                      {offlineInspect.manifest.tag}
                    </Badge>
                    <Badge tone="neutral">
                      #{offlineInspect.manifest.buildId}
                    </Badge>
                    {offlineInspect.sha256sumsPresent && (
                      <Badge tone="neutral">
                        {t.updates.offlineShaSumsFound}
                      </Badge>
                    )}
                  </div>

                  <div className="grid grid-cols-1 sm:grid-cols-3 gap-2 text-[11px]">
                    {offlineInspect.components.map((comp) => {
                      const tone: BadgeTone = !comp.required
                        ? "neutral"
                        : comp.found && comp.sizeMatches
                        ? "success"
                        : "danger";
                      const statusText = !comp.required
                        ? t.updates.offlineCachedTag
                        : !comp.found
                        ? t.updates.offlineMissingTag
                        : !comp.sizeMatches
                        ? t.updates.offlineSizeMismatchTag
                        : t.updates.offlineFoundTag;
                      return (
                        <div
                          key={comp.name}
                          className="rounded-[6px] bg-[var(--bg-surface)] border border-[var(--border-subtle)] px-2.5 py-2 space-y-1"
                        >
                          <div className="flex items-center justify-between gap-2">
                            <span className="font-medium uppercase text-[var(--text-primary)]">
                              {comp.name}
                            </span>
                            <Badge tone={tone}>
                              {comp.required
                                ? `${t.updates.offlineRequiredTag} · ${statusText}`
                                : statusText}
                            </Badge>
                          </div>
                          <div className="font-mono text-[10.5px] text-[var(--text-tertiary)] truncate" title={comp.asset}>
                            {comp.asset} · {formatBytes(comp.expectedSize)}
                          </div>
                        </div>
                      );
                    })}
                  </div>

                  {offlineInspect.missingOrMismatched.length > 0 && (
                    <div className="text-[11px] text-[var(--danger-text)] space-y-0.5">
                      {offlineInspect.missingOrMismatched.map((m) => (
                        <div key={m}>{m}</div>
                      ))}
                    </div>
                  )}

                  {offlineChannelBlock && (
                    <div className="rounded-[8px] border border-[var(--danger-border)] bg-[var(--danger-bg)] text-[var(--danger-text)] px-3 py-2 text-[11.5px] flex items-center gap-2">
                      <ShieldAlert className="w-4 h-4 shrink-0" />
                      <span>{offlineChannelBlock}</span>
                    </div>
                  )}
                  {offlineInspect.plan.looksLikeBetaOrCustomDir && (
                    <div className="rounded-[8px] border border-[var(--danger-border)] bg-[var(--danger-bg)] text-[var(--danger-text)] px-3 py-2 text-[11.5px] space-y-0.5">
                      <div className="font-semibold flex items-center gap-1.5">
                        <ShieldAlert className="w-3.5 h-3.5 shrink-0" />
                        <span>{t.updates.betaOrCustomDirWarnTitle}</span>
                      </div>
                      <p className="opacity-90">
                        {t.updates.betaOrCustomDirWarnDesc}
                      </p>
                    </div>
                  )}
                  {offlineInspect.plan.pendingRecovery && (
                    <div className="text-[11px] text-[var(--warn-text)]">
                      {t.updates.pendingRecoveryDesc}
                    </div>
                  )}
                  {offlineInspect.plan.launcherTooOld && (
                    <div className="text-[11px] text-[var(--danger-text)]">
                      {t.updates.launcherTooOldWarn}
                    </div>
                  )}
                  {offlineInspect.plan.downgradeBlocked && (
                    <div className="text-[11px] text-[var(--danger-text)]">
                      {t.updates.downgradeBlockedWarn}
                    </div>
                  )}

                  {offlineNeedsConfirmGate && (
                    <label className="flex items-start gap-2 text-[12px] text-[var(--text-primary)] cursor-pointer select-none">
                      <input
                        type="checkbox"
                        className="mt-0.5"
                        checked={offlineConfirmChecked}
                        disabled={anyUpdaterBusy}
                        onChange={(e) =>
                          setOfflineConfirmChecked(e.target.checked)
                        }
                      />
                      <span>{t.updates.offlineConfirmLabel}</span>
                    </label>
                  )}

                  <div className="flex flex-wrap items-center gap-2 pt-0.5">
                    <button
                      type="button"
                      disabled={!canApplyOffline}
                      onClick={handleApplyOffline}
                      className="fluent-btn-primary h-8 px-3.5 rounded-[6px] text-[12px] font-medium flex items-center gap-1.5 disabled:opacity-40"
                    >
                      {applyingOffline ? (
                        <Loader2 className="w-3.5 h-3.5 animate-spin" />
                      ) : (
                        <DownloadCloud className="w-3.5 h-3.5" />
                      )}
                      {applyingOffline
                        ? t.updates.offlineApplying
                        : t.updates.offlineApplyBtn}
                    </button>
                    {applyingOffline && (
                      <button
                        type="button"
                        disabled={cancelling}
                        onClick={handleCancelUpdater}
                        className="h-8 px-3 rounded-[6px] border border-[var(--danger-border)] bg-[var(--danger-bg)] text-[var(--danger-text)] text-[12px] font-medium flex items-center gap-1.5 disabled:opacity-50"
                      >
                        <XCircle className="w-3.5 h-3.5" />
                        {cancelling
                          ? t.updates.cancelling
                          : t.updates.cancelAction}
                      </button>
                    )}
                  </div>

                  <ProgressPanel
                    progress={enhancedProgress}
                    stageLabel={t.updates.progressStage}
                    active={applyingOffline}
                  />
                </div>
              )}
            </div>
          </ExpanderCard>

        </section>

        {/* =====================================================================
            SECTION B: RajaLauncher Independent Self-Updater
           ===================================================================== */}
        <section hidden={section !== "launcher"} className="space-y-3 pb-4">
          <SectionTitle
            right={
              <span className="text-[11px] font-mono text-[var(--text-tertiary)]">
                {t.updates.launcherRepoHint}
              </span>
            }
          >
            {t.updates.launcherSection}
          </SectionTitle>

          <SettingsRow
            icon={<Sparkles className="w-4 h-4 text-[var(--accent)]" />}
            title={
              <div className="flex items-center gap-2">
                <span>{t.updates.currentLauncherVer}</span>
                <Badge tone="neutral" className="font-mono">
                  v{launcherVersion}
                </Badge>
              </div>
            }
            description={t.updates.launcherRestartNotice}
            control={
              <button
                type="button"
                disabled={checkingLauncher || anyUpdaterBusy}
                onClick={handleCheckLauncherUpdate}
                className="fluent-btn-secondary h-8 px-3 rounded-[6px] text-[12px] font-medium flex items-center gap-1.5 disabled:opacity-40"
              >
                <RefreshCw
                  className={`w-3.5 h-3.5 ${
                    checkingLauncher ? "animate-spin" : ""
                  }`}
                />
                {checkingLauncher
                  ? t.updates.checking
                  : t.updates.checkLauncherUpdate}
              </button>
            }
          />

          {launcherCheck && (
            <div className="surface-card p-4 space-y-3">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <div className="flex flex-wrap items-center gap-2">
                  {launcherCheck.updateAvailable ? (
                    <Badge tone="accent">
                      {t.updates.launcherUpdateAvailable}: v
                      {launcherCheck.manifest.version}
                    </Badge>
                  ) : isStaleCacheFeed(launcherCheck.releaseFeed) ? (
                    <Badge tone="warn">
                      <AlertTriangle className="w-3 h-3" />
                      {t.updates.launcherMatchesStaleCache}
                    </Badge>
                  ) : (
                    <Badge tone="success">
                      <CheckCircle2 className="w-3 h-3" />
                      {t.updates.launcherUpToDate}
                    </Badge>
                  )}
                  <Badge tone="neutral" className="font-mono">
                    {launcherCheck.manifest.tag}
                  </Badge>
                  <span className="text-[11px] font-mono text-[var(--text-tertiary)]">
                    {launcherCheck.manifest.asset} ·{" "}
                    {formatBytes(launcherCheck.manifest.size)} · SHA-256{" "}
                    {shortSha(launcherCheck.manifest.sha256)}
                  </span>
                </div>

                {launcherCheck.releaseHtmlUrl && (
                  <button
                    type="button"
                    onClick={() => openUrl(launcherCheck.releaseHtmlUrl)}
                    className="fluent-btn-secondary h-7 px-2.5 rounded-[6px] text-[11px] font-medium flex items-center gap-1"
                  >
                    <ExternalLink className="w-3 h-3" />
                    {t.updates.openReleasePage}
                  </button>
                )}
              </div>

              <ReleaseFeedNotices feed={launcherCheck.releaseFeed} t={t} />

              {launcherCheck.manifest.notes && (
                <pre className="rounded-[8px] border border-[var(--border-subtle)] bg-[var(--bg-surface-subtle)] p-3 text-[11.5px] text-[var(--text-secondary)] whitespace-pre-wrap max-h-36 overflow-y-auto font-sans leading-relaxed">
                  {launcherCheck.manifest.notes}
                </pre>
              )}

              <ProgressPanel
                progress={launcherProgress}
                stageLabel={t.updates.progressStage}
                active={updatingLauncher}
              />

              {launcherCheck.updateAvailable && (
                <div className="flex flex-wrap items-center gap-2">
                  <button
                    type="button"
                    disabled={anyUpdaterBusy || gameRunning || mirrorInvalid}
                    onClick={handleApplyLauncherUpdate}
                    className="fluent-btn-primary h-9 px-4 rounded-[7px] text-[12px] font-medium flex items-center gap-1.5 disabled:opacity-40"
                  >
                    {updatingLauncher ? (
                      <Loader2 className="w-3.5 h-3.5 animate-spin" />
                    ) : (
                      <DownloadCloud className="w-3.5 h-3.5" />
                    )}
                    {updatingLauncher
                      ? t.updates.launcherUpdating
                      : t.updates.downloadAndRestart}
                  </button>

                  {updatingLauncher && (
                    <button
                      type="button"
                      disabled={cancelling}
                      onClick={handleCancelUpdater}
                      className="h-9 px-3 rounded-[7px] border border-[var(--danger-border)] bg-[var(--danger-bg)] text-[var(--danger-text)] text-[12px] font-medium flex items-center gap-1.5 disabled:opacity-50"
                    >
                      <XCircle className="w-3.5 h-3.5" />
                      {cancelling
                        ? t.updates.cancelling
                        : t.updates.cancelAction}
                    </button>
                  )}
                </div>
              )}
            </div>
          )}
        </section>

        {/* =====================================================================
            SECTION C: Standalone Bundled Java Runtime Installer & Updater
           ===================================================================== */}
        <section hidden={section !== "runtime"} className="space-y-3 pb-4">
          <SectionTitle
            right={
              <span className="text-[11px] font-mono text-[var(--text-tertiary)]">
                {t.updates.runtimeRepoHint}
              </span>
            }
          >
            {t.updates.runtimeSection}
          </SectionTitle>

          <div className="surface-card p-4 space-y-3.5">
            {!activeInstance && (
              <div className="rounded-[8px] border border-[var(--border-subtle)] bg-[var(--bg-surface-subtle)] px-3 py-2 text-[12px] text-[var(--text-secondary)]">
                {t.updates.runtimePortableHint}
              </div>
            )}

            <div className="rounded-[8px] border border-[var(--border-subtle)] bg-[var(--bg-surface-subtle)] px-3.5 py-2.5 space-y-2">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <span className="text-[11px] font-semibold uppercase tracking-[0.04em] text-[var(--text-tertiary)]">
                  {t.updates.runtimeTargetPathLabel}
                </span>
                {checkingRuntime && (
                  <Loader2 className="w-3.5 h-3.5 text-[var(--text-tertiary)] animate-spin" />
                )}
              </div>
              <div className="text-[12px] font-mono text-[var(--text-primary)] break-all">
                {runtimeStatus?.installTargetDir ||
                  (activeInstance
                    ? `${activeInstance.gameDir.replace(/[\\/]+$/, "")}\\runtime`
                    : "runtime\\")}
              </div>

              {runtimeStatus && (
                <div className="flex flex-wrap items-center gap-2 pt-1 text-[12px]">
                  {runtimeStatus.bundledExists ? (
                    <Badge tone="success">
                      <CheckCircle2 className="w-3 h-3" />
                      {t.updates.runtimeStatusInstalled}
                      {runtimeStatus.installedRuntimeVersion
                        ? ` (Java ${runtimeStatus.installedRuntimeVersion})`
                        : ""}
                    </Badge>
                  ) : (
                    <Badge tone="neutral">
                      <XCircle className="w-3 h-3" />
                      {t.updates.runtimeStatusMissing}
                    </Badge>
                  )}

                  {runtimeStatus.bundledExists &&
                    (runtimeStatus.downgradeBlocked ? (
                      <Badge tone="warn">
                        <AlertTriangle className="w-3 h-3" />
                        {t.updates.runtimeDowngradeBlocked}
                      </Badge>
                    ) : runtimeStatus.updateAvailable ? (
                      <Badge tone="accent">
                        {t.updates.runtimeUpdateAvailable}
                      </Badge>
                    ) : isStaleCacheFeed(runtimeStatus.releaseFeed) ? (
                      <Badge tone="warn">
                        <AlertTriangle className="w-3 h-3" />
                        {t.updates.runtimeMatchesStaleCache}
                      </Badge>
                    ) : (
                      <Badge tone="success">
                        {t.updates.runtimeUpToDate}
                      </Badge>
                    ))}

                  <Badge tone="neutral" className="font-mono">
                    {runtimeStatus.latestTag} · Java{" "}
                    {runtimeStatus.expectedJavaMajor}
                  </Badge>
                  <Badge tone="neutral" className="font-mono">
                    {t.updates.runtimeComponentId}:{" "}
                    {runtimeStatus.latestRuntimeVersion}
                  </Badge>
                  <span className="text-[11px] font-mono text-[var(--text-tertiary)]">
                    {runtimeStatus.runtimeAssetName} ·{" "}
                    {formatBytes(runtimeStatus.runtimeSizeBytes)}
                  </span>
                </div>
              )}
            </div>

            {runtimeCheckError && (
              <div className="rounded-[8px] border border-[var(--danger-border)] bg-[var(--danger-bg)] text-[var(--danger-text)] px-3 py-2 text-[12px] flex items-start gap-2">
                <AlertTriangle className="w-4 h-4 shrink-0 mt-0.5" />
                <div className="min-w-0 flex-1 space-y-0.5">
                  <div className="font-medium">{t.updates.runtimeCheckFailed}</div>
                  <div className="text-[11px] font-mono break-all opacity-90">
                    {runtimeCheckError}
                  </div>
                </div>
              </div>
            )}

            <ReleaseFeedNotices feed={runtimeStatus?.releaseFeed} t={t} />

            {runtimeStatus?.downgradeBlocked && (
              <div className="rounded-[8px] border border-[var(--danger-border)] bg-[var(--danger-bg)] text-[var(--danger-text)] px-3 py-2 text-[12px] flex items-start gap-2">
                <ShieldAlert className="w-4 h-4 shrink-0 mt-0.5" />
                <span>
                  {t.updates.downgradeBlockedWarn}
                  {runtimeStatus.installedBuildId != null
                    ? ` (#${runtimeStatus.installedBuildId} → #${runtimeStatus.latestBuildId})`
                    : ""}
                </span>
              </div>
            )}

            {runtimeStatus?.targetCoreCompatibilityWarning && (
              <div className="rounded-[8px] border border-[var(--warn-border)] bg-[var(--warn-bg)] text-[var(--warn-text)] px-3 py-2 text-[12px] flex items-start gap-2">
                <AlertTriangle className="w-4 h-4 shrink-0 mt-0.5" />
                <span>{runtimeStatus.targetCoreCompatibilityWarning}</span>
              </div>
            )}

            {runtimeResultWarning && (
              <div className="rounded-[8px] border border-[var(--warn-border)] bg-[var(--warn-bg)] text-[var(--warn-text)] px-3 py-2 text-[12px] flex items-start gap-2">
                <AlertTriangle className="w-4 h-4 shrink-0 mt-0.5" />
                <span>{runtimeResultWarning}</span>
              </div>
            )}

            {gameRunning && (
              <div className="rounded-[8px] border border-[var(--warn-border)] bg-[var(--warn-bg)] text-[var(--warn-text)] px-3 py-2 text-[12px] flex items-center gap-2">
                <AlertTriangle className="w-4 h-4 shrink-0" />
                <span>{t.updates.gameRunningWarn}</span>
              </div>
            )}

            {mirrorInvalid && (
              <div className="rounded-[8px] border border-[var(--danger-border)] bg-[var(--danger-bg)] text-[var(--danger-text)] px-3 py-2 text-[12px]">
                {t.updates.mirrorInvalidHttps}
              </div>
            )}

            <div className="flex flex-wrap items-center gap-2 pt-0.5">
              <button
                type="button"
                disabled={anyUpdaterBusy}
                onClick={() => void handleCheckRuntimeUpdate(Boolean(runtimeCheckError))}
                className="fluent-btn-secondary h-9 px-3.5 rounded-[7px] text-[12px] font-medium flex items-center gap-1.5 disabled:opacity-40"
              >
                <RefreshCw
                  className={`w-3.5 h-3.5 ${
                    checkingRuntime ? "animate-spin" : ""
                  }`}
                />
                {checkingRuntime
                  ? t.updates.checking
                  : runtimeCheckError
                  ? t.runtime.bundledRetryCheck
                  : t.updates.runtimeCheckBtn}
              </button>

              <button
                type="button"
                disabled={
                  anyUpdaterBusy ||
                  gameRunning ||
                  mirrorInvalid ||
                  !runtimeStatus ||
                  Boolean(runtimeStatus.downgradeBlocked)
                }
                onClick={handleInstallOrUpdateRuntime}
                className="fluent-btn-primary h-9 px-4 rounded-[7px] text-[12px] font-medium flex items-center gap-1.5 disabled:opacity-40"
              >
                {installingRuntime ? (
                  <Loader2 className="w-3.5 h-3.5 animate-spin" />
                ) : (
                  <DownloadCloud className="w-3.5 h-3.5" />
                )}
                {installingRuntime
                  ? t.updates.runtimeInstalling
                  : !runtimeStatus?.bundledExists
                  ? t.updates.runtimeInstallBtn
                  : runtimeStatus.updateAvailable
                  ? t.updates.runtimeUpdateBtn
                  : t.updates.runtimeReinstallBtn}
              </button>

              {installingRuntime && (
                <button
                  type="button"
                  disabled={cancelling}
                  onClick={handleCancelUpdater}
                  className="h-9 px-3 rounded-[7px] border border-[var(--danger-border)] bg-[var(--danger-bg)] text-[var(--danger-text)] text-[12px] font-medium flex items-center gap-1.5 disabled:opacity-50"
                >
                  <XCircle className="w-3.5 h-3.5" />
                  {cancelling
                    ? t.updates.cancelling
                    : t.updates.cancelAction}
                </button>
              )}
            </div>

            <ProgressPanel
              progress={runtimeProgress}
              stageLabel={t.updates.progressStage}
              active={installingRuntime}
            />
          </div>
        </section>

        {/* Collapsible Advanced Section */}
        <ExpanderCard
          icon={<Settings2 className="w-4 h-4" />}
          title={t.updates.advancedTitle}
          subtitle={t.updates.advancedSubtitle}
          open={advancedOpen}
          onToggle={() => setAdvancedOpen((v) => !v)}
        >
          <div className="space-y-3">
            <div className="space-y-1.5">
              <label className="text-[12px] font-medium text-[var(--text-primary)]">
                {t.updates.mirrorUrlLabel}
              </label>
              <div className="flex flex-wrap items-center gap-2">
                <input
                  type="url"
                  disabled={anyUpdaterBusy || savingMirror}
                  value={mirrorBaseUrl}
                  onChange={(e) => setMirrorBaseUrl(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter" && !mirrorInvalid && mirrorDirty) {
                      void handleSaveMirrorUrl(mirrorBaseUrl);
                    }
                  }}
                  placeholder={t.updates.mirrorUrlPlaceholder}
                  className="fluent-input flex-1 min-w-[220px] h-8 px-2.5 text-[12px] font-mono"
                />
                <button
                  type="button"
                  disabled={anyUpdaterBusy || savingMirror || mirrorInvalid || !mirrorDirty}
                  onClick={() => void handleSaveMirrorUrl(mirrorBaseUrl)}
                  className="fluent-btn-secondary h-8 px-3 rounded-[6px] text-[12px] font-medium disabled:opacity-40"
                >
                  {savingMirror ? t.updates.mirrorSaving : t.updates.mirrorSaveBtn}
                </button>
                <button
                  type="button"
                  disabled={
                    anyUpdaterBusy ||
                    savingMirror ||
                    (!mirrorBaseUrl.trim() && !savedMirrorBaseUrl.trim())
                  }
                  onClick={() => void handleSaveMirrorUrl(null)}
                  className="fluent-btn-secondary h-8 px-3 rounded-[6px] text-[12px] font-medium disabled:opacity-40"
                >
                  {t.updates.mirrorClearBtn}
                </button>
              </div>
              {mirrorInvalid ? (
                <p className="text-[11px] text-[var(--danger-text)]">
                  {t.updates.mirrorInvalidHttps}
                </p>
              ) : (
                <p className="text-[11px] text-[var(--text-tertiary)]">
                  {t.updates.mirrorUrlNote}
                </p>
              )}
            </div>

            <div hidden={section !== "game"} className="space-y-1.5">
              <label className="text-[12px] font-medium text-[var(--text-primary)]">
                {t.updates.customInstanceNameLabel}
              </label>
              <input
                type="text"
                disabled={anyUpdaterBusy} value={customInstanceName}
                onChange={(e) => setCustomInstanceName(e.target.value)}
                placeholder={t.updates.customInstanceNamePlaceholder}
                className="fluent-input w-full h-8 px-2.5 text-[12px]"
              />
            </div>

            <div className="flex items-center justify-between gap-4 pt-1">
              <div>
                <div className="text-[12px] font-medium text-[var(--text-primary)]">
                  {t.updates.includePrereleaseLabel}
                </div>
                <div className="text-[11px] text-[var(--text-tertiary)]">
                  {t.updates.includePrereleaseDesc}
                </div>
              </div>
              <ToggleSwitch
                checked={includePrerelease}
                disabled={anyUpdaterBusy}
                onChange={value => {
                  setIncludePrerelease(value);
                  setEnhancedCheck(null);
                  setLauncherCheck(null);
                  setRuntimeStatus(null);
                  setEnhancedPlan(null);
                  setConfirmGateChecked(false);
                }}
                label={t.updates.includePrereleaseLabel}
              />
            </div>
          </div>
        </ExpanderCard>

        {/* =====================================================================
            SECTION D: Multi-Source MOD Updates (shared with Mod / Agent view)
           ===================================================================== */}
        <section hidden={section !== "mods"} className="space-y-3 pb-4">
          {activeInstance ? (
            <ModUpdatesPanel
              key={activeInstance.id}
              t={t}
              language={language}
              instance={activeInstance}
              gameRunning={gameRunning}
              onRescan={onRuntimeUpdated}
              notify={notify}
            />
          ) : (
            <div className="surface-card p-6 text-center text-[13px] text-[var(--text-secondary)]">
              {c.noGame}
            </div>
          )}
        </section>
      </div>
    </div>
  );
};
