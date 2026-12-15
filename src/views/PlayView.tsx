import React, { useEffect, useState } from "react";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import {
  Play,
  Sliders,
  Square,
  Cpu,
  Puzzle,
  Globe,
  Bookmark,
  FileCode2,
  FolderOpen,
  ShieldCheck,
  Terminal,
  Copy,
  Check,
  Trash2,
  Plus,
  User,
  UserPlus,
  Pencil,
  Database,
  X,
  AlertTriangle,
  ArrowUpRight,
  Disc3,
  Volume2,
  Keyboard,
  Activity,
  Zap,
} from "lucide-react";
import { api } from "../api";
import {
  Badge,
  ExpanderCard,
  SectionTitle,
  ToggleSwitch,
} from "../components/ui";
import type { BadgeTone } from "../components/ui";
import type { Translations } from "../i18n";
import {
  getPerfFlagOverrides,
  normalizeWasapiMode,
  type BatImportSuggestion,
  type GameInstance,
  type GameScanResult,
  type GameStateEvent,
  type LaunchPreset,
  type WasapiMode,
} from "../types";

interface Props {
  t: Translations;
  instance: GameInstance;
  scan: GameScanResult | null;
  gameState: GameStateEvent;
  launchPlayerId: string;
  activePlayerId: string;
  onSwitchLaunchPlayer: (playerId: string) => Promise<void>;
  onCreatePlayerProfile: (
    playerId: string,
    displayName: string | null,
    activate: boolean
  ) => Promise<void>;
  onRenamePlayerDisplayName: (playerId: string, displayName: string) => Promise<void>;
  onUpdateInstance: (next: GameInstance) => Promise<void>;
  onLaunch: (mode: string, bmsFile?: string) => Promise<void>;
  onStop: () => Promise<void>;
  onNavigate: (tab: string) => void;
  notify: (msg: string, isError?: boolean) => void;
}

function formatScoreDbSize(bytes: number): string {
  if (bytes >= 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  if (bytes >= 1024) return `${Math.round(bytes / 1024)} KB`;
  return `${bytes} B`;
}

const MAX_PLAYER_UTF16_LEN = 64;

const VARIANT_TONE: Record<string, BadgeTone> = {
  endlessdream: "accent",
  lr2oraja: "neutral",
  beatoraja: "success",
  arena: "warn",
  custom: "neutral",
};

export const PlayView: React.FC<Props> = ({
  t,
  instance,
  scan,
  gameState,
  launchPlayerId,
  activePlayerId,
  onSwitchLaunchPlayer,
  onCreatePlayerProfile,
  onRenamePlayerDisplayName,
  onUpdateInstance,
  onLaunch,
  onStop,
  onNavigate,
  notify,
}) => {
  const [presetName, setPresetName] = useState("");
  const [showBatModal, setShowBatModal] = useState(false);
  const [showBmsExpander, setShowBmsExpander] = useState(false);
  const [showCmdExpander, setShowCmdExpander] = useState(false);
  const [cmdPreview, setCmdPreview] = useState("");
  const [copiedCmd, setCopiedCmd] = useState(false);
  const [bmsPath, setBmsPath] = useState("");
  const [playerBusy, setPlayerBusy] = useState(false);
  const [showNewPlayerForm, setShowNewPlayerForm] = useState(false);
  const [newPlayerId, setNewPlayerId] = useState("");
  const [newDisplayName, setNewDisplayName] = useState("");
  const [activateNewPlayer, setActivateNewPlayer] = useState(true);
  const [showRenameForm, setShowRenameForm] = useState(false);
  const [renameDraft, setRenameDraft] = useState("");

  useEffect(() => {
    if (!showCmdExpander) return;
    api
      .getCommandPreview(instance.id, "play")
      .then(setCmdPreview)
      .catch((e) => setCmdPreview(String(e)));
  }, [showCmdExpander, instance]);

  const activeRuntime =
    scan?.runtimes.find((r) => r.source === instance.runtimeMode && r.exists) ||
    scan?.runtimes.find((r) => r.exists && r.hasJavafx) ||
    scan?.runtimes.find((r) => r.exists);

  const selectedCoreInfo = scan?.coreJars.find(
    (j) => j.relPath === instance.selectedCoreJar
  );

  const toggleMod = async (modId: string) => {
    const nextMods = instance.mods.map((m) =>
      m.id === modId ? { ...m, enabled: !m.enabled } : m
    );
    await onUpdateInstance({ ...instance, mods: nextMods, activePresetId: null });
  };

  const toggleIr = async (relPath: string) => {
    const exists = instance.enabledIrPaths.includes(relPath);
    const nextIrs = exists
      ? instance.enabledIrPaths.filter((p) => p !== relPath)
      : [...instance.enabledIrPaths, relPath];
    await onUpdateInstance({
      ...instance,
      enabledIrPaths: nextIrs,
      activePresetId: null,
    });
  };

  const selectCore = async (relPath: string) => {
    await onUpdateInstance({
      ...instance,
      selectedCoreJar: relPath,
      activePresetId: null,
    });
  };

  const savePreset = async () => {
    const name = presetName.trim();
    if (!name || !instance.selectedCoreJar) return;
    const preset: LaunchPreset = {
      id: crypto.randomUUID(),
      name,
      coreJar: instance.selectedCoreJar,
      enabledModIds: instance.mods.filter((m) => m.enabled).map((m) => m.id),
      enabledIrPaths: [...instance.enabledIrPaths],
      jvmMaxMemMb: instance.jvmMaxMemMb,
      jvmExtraArgs: instance.jvmExtraArgs,
      processPriority: instance.processPriority,
    };
    await onUpdateInstance({
      ...instance,
      presets: [...instance.presets, preset],
      activePresetId: preset.id,
    });
    setPresetName("");
    notify(t.app.saved);
  };

  const applyPreset = async (preset: LaunchPreset) => {
    const nextMods = instance.mods.map((m) => ({
      ...m,
      enabled: preset.enabledModIds.includes(m.id),
    }));
    await onUpdateInstance({
      ...instance,
      selectedCoreJar: preset.coreJar,
      mods: nextMods,
      enabledIrPaths: [...preset.enabledIrPaths],
      jvmMaxMemMb: preset.jvmMaxMemMb,
      jvmExtraArgs: preset.jvmExtraArgs,
      processPriority: preset.processPriority,
      activePresetId: preset.id,
    });
  };

  const deletePreset = async (id: string) => {
    await onUpdateInstance({
      ...instance,
      presets: instance.presets.filter((p) => p.id !== id),
      activePresetId: instance.activePresetId === id ? null : instance.activePresetId,
    });
  };

  const importBat = async (bat: BatImportSuggestion) => {
    const nextMods = instance.mods.map((m) => {
      const mLower = m.jarPath.toLowerCase();
      const matched = bat.agentJars.some((a) => {
        const aLower = a.toLowerCase();
        return (
          mLower === aLower ||
          mLower.endsWith(aLower) ||
          aLower.endsWith(mLower) ||
          (aLower.includes("agent") &&
            mLower.includes("osuraja") &&
            bat.rawPreview.toLowerCase().includes("osuraja")) ||
          (aLower.includes("agent") &&
            mLower.includes("cytus") &&
            bat.rawPreview.toLowerCase().includes("cytus"))
        );
      });
      if (matched && bat.companionCmd && !m.preLaunchCmd) {
        return { ...m, enabled: true, preLaunchCmd: bat.companionCmd };
      }
      return { ...m, enabled: matched };
    });

    const coreJar = bat.coreJar || instance.selectedCoreJar || "";
    const preset: LaunchPreset = {
      id: crypto.randomUUID(),
      name: bat.fileName.replace(/\.bat$/i, ""),
      coreJar,
      enabledModIds: nextMods.filter((m) => m.enabled).map((m) => m.id),
      enabledIrPaths: [...instance.enabledIrPaths],
      jvmMaxMemMb: bat.maxMemMb || instance.jvmMaxMemMb,
      jvmExtraArgs: instance.jvmExtraArgs,
      processPriority: instance.processPriority,
    };

    await onUpdateInstance({
      ...instance,
      selectedCoreJar: coreJar || instance.selectedCoreJar,
      mods: nextMods,
      jvmMaxMemMb: preset.jvmMaxMemMb,
      presets: [...instance.presets, preset],
      activePresetId: preset.id,
    });
    setShowBatModal(false);
    notify(`${t.app.saved}: ${preset.name}`);
  };

  const pickBmsFile = async () => {
    const selected = await openDialog({
      multiple: false,
      filters: [{ name: "BMS Chart", extensions: ["bms", "bme", "bml", "pms", "bmson"] }],
    });
    if (typeof selected === "string") setBmsPath(selected);
  };

  const copyCommand = async () => {
    await navigator.clipboard.writeText(cmdPreview);
    setCopiedCmd(true);
    setTimeout(() => setCopiedCmd(false), 1500);
  };

  const players = scan?.players || [];
  const launchProfile = players.find((p) => p.id === launchPlayerId) || null;
  const trimmedNewId = newPlayerId.trim();
  const newIdDuplicate = Boolean(
    trimmedNewId && players.some((p) => p.id.toLowerCase() === trimmedNewId.toLowerCase())
  );
  const newIdInvalid = Boolean(
    trimmedNewId &&
      (trimmedNewId === "." ||
        trimmedNewId === ".." ||
        trimmedNewId.startsWith(".") ||
        trimmedNewId.endsWith(".") ||
        /[\\/:*?"<>|\x00-\x1f]/.test(trimmedNewId))
  );
  const newIdReserved = Boolean(
    trimmedNewId && /^(con|prn|aux|nul|com[1-9]|lpt[1-9])(\.|$)/i.test(trimmedNewId)
  );
  const newIdTooLong = trimmedNewId.length > MAX_PLAYER_UTF16_LEN;
  const newDisplayNameTooLong = newDisplayName.trim().length > MAX_PLAYER_UTF16_LEN;
  const trimmedRename = renameDraft.trim();
  const renameTooLong = trimmedRename.length > MAX_PLAYER_UTF16_LEN;

  const handleSwitchPlayer = async (nextId: string) => {
    if (!nextId || nextId === launchPlayerId || gameState.running) return;
    setPlayerBusy(true);
    try {
      await onSwitchLaunchPlayer(nextId);
      setShowRenameForm(false);
    } catch {
      // notified by parent
    } finally {
      setPlayerBusy(false);
    }
  };

  const openRenameForm = () => {
    if (!launchProfile) return;
    setRenameDraft(launchProfile.name || launchProfile.id);
    setShowRenameForm((v) => !v);
    setShowNewPlayerForm(false);
  };

  const submitRename = async () => {
    if (!launchPlayerId || gameState.running) return;
    if (!trimmedRename) {
      notify(t.player.errEmptyDisplayName, true);
      return;
    }
    if (renameTooLong) {
      notify(t.player.errDisplayNameTooLong, true);
      return;
    }
    setPlayerBusy(true);
    try {
      await onRenamePlayerDisplayName(launchPlayerId, trimmedRename);
      setShowRenameForm(false);
    } catch {
      // notified by parent
    } finally {
      setPlayerBusy(false);
    }
  };

  const submitCreatePlayer = async () => {
    if (gameState.running) return;
    if (!trimmedNewId) {
      notify(t.player.errEmptyId, true);
      return;
    }
    if (newIdInvalid) {
      notify(t.player.errInvalidId, true);
      return;
    }
    if (newIdReserved) {
      notify(t.player.errReservedId, true);
      return;
    }
    if (newIdTooLong) {
      notify(t.player.errIdTooLong, true);
      return;
    }
    if (newDisplayNameTooLong) {
      notify(t.player.errDisplayNameTooLong, true);
      return;
    }
    if (newIdDuplicate) {
      notify(t.player.errDuplicateId, true);
      return;
    }
    setPlayerBusy(true);
    try {
      await onCreatePlayerProfile(
        trimmedNewId,
        newDisplayName.trim() || null,
        activateNewPlayer
      );
      setNewPlayerId("");
      setNewDisplayName("");
      setShowNewPlayerForm(false);
    } catch {
      // notified by parent
    } finally {
      setPlayerBusy(false);
    }
  };

  const enabledModCount = instance.mods.filter((m) => m.enabled).length;
  const enabledIrCount = instance.enabledIrPaths.length;
  const wasapiMode = normalizeWasapiMode(instance.wasapiMode);
  const windowsRawKeyboard = Boolean(instance.windowsRawKeyboard);
  const audioDiagnostics = Boolean(instance.audioDiagnostics);
  const perfOverrides = getPerfFlagOverrides(instance);
  const hasAnyPerfFlag =
    wasapiMode !== "off" ||
    windowsRawKeyboard ||
    audioDiagnostics ||
    Boolean(
      perfOverrides.wasapiMode ||
        perfOverrides.windowsRawKeyboard ||
        perfOverrides.audioDiagnostics
    );

  return (
    <div className="h-full overflow-y-auto">
      <div className="max-w-[1040px] mx-auto px-6 py-5 space-y-4">
        {/* Compact Page Header with inline metadata pills */}
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="min-w-0">
            <h1 className="text-[22px] font-semibold tracking-[-0.015em] text-[var(--text-primary)] leading-tight">
              {instance.name}
            </h1>
            <div className="text-[12px] font-mono text-[var(--text-tertiary)] truncate mt-0.5">
              {instance.gameDir}
            </div>
          </div>

          <div className="flex flex-wrap items-center gap-1.5">
            <button onClick={() => onNavigate("settings:player")}>
              <Badge tone="neutral" className="hover:border-[var(--border-strong)] transition">
                <User className="w-3 h-3" />
                {launchProfile
                  ? `${launchProfile.name} (${launchProfile.id})`
                  : launchPlayerId || "—"}
              </Badge>
            </button>
            <button onClick={() => onNavigate("runtime")}>
              <Badge
                tone={activeRuntime?.hasJavafx ? "success" : "warn"}
                className="transition"
              >
                <Cpu className="w-3 h-3" />
                {activeRuntime
                  ? `Java ${activeRuntime.version}${activeRuntime.hasJavafx ? " · FX" : ""}`
                  : t.runtime.notFound}
              </Badge>
            </button>
            <button onClick={() => onNavigate("runtime")}>
              <Badge tone={instance.protectConfig ? "accent" : "neutral"}>
                <ShieldCheck className="w-3 h-3" />
                Config Guard
              </Badge>
            </button>
          </div>
        </div>

        {/* Compact Launch Player Profile Control Bar */}
        <section className="surface-card px-4 py-3 space-y-2.5">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <div className="flex flex-wrap items-center gap-2 min-w-0">
              <span className="inline-flex items-center gap-1.5 text-[12px] font-medium text-[var(--text-secondary)]">
                <User className="w-3.5 h-3.5 text-[var(--accent)]" />
                {t.player.launchPlayerLabel}:
              </span>
              <span className="text-[13px] font-semibold text-[var(--text-primary)] truncate">
                {launchProfile
                  ? `${launchProfile.name} (${launchProfile.id})`
                  : launchPlayerId || t.player.noPlayers}
              </span>
              {launchProfile ? (
                <Badge tone={launchProfile.hasScoreDb ? "success" : "neutral"}>
                  <Database className="w-3 h-3" />
                  {launchProfile.hasScoreDb
                    ? `${t.player.scoreDbPresent} · ${formatScoreDbSize(launchProfile.scoreDbSize)}`
                    : t.player.scoreDbMissing}
                </Badge>
              ) : (
                launchPlayerId && (
                  <Badge tone="warn">
                    <AlertTriangle className="w-3 h-3" />
                    {t.player.missingLaunchPlayer}
                  </Badge>
                )
              )}
              {activePlayerId && launchPlayerId && activePlayerId !== launchPlayerId && (
                <button
                  onClick={() => onNavigate("settings:player")}
                  title={t.player.editingDiffersWarning}
                >
                  <Badge tone="warn">
                    {t.player.editingPlayerLabel}: {activePlayerId}
                  </Badge>
                </button>
              )}
            </div>

            <div className="flex flex-wrap items-center gap-1.5 shrink-0">
              <select
                value={launchPlayerId}
                disabled={playerBusy || gameState.running || players.length === 0}
                onChange={(e) => handleSwitchPlayer(e.target.value)}
                aria-label={t.player.switchLaunchPlayer}
                className="fluent-input h-7 px-2 text-[12px] font-medium min-w-[140px] max-w-[210px] disabled:opacity-50"
              >
                {players.length === 0 && (
                  <option value="">{t.player.noPlayers}</option>
                )}
                {!launchProfile && launchPlayerId && (
                  <option value={launchPlayerId}>{launchPlayerId}</option>
                )}
                {players.map((p) => (
                  <option key={p.id} value={p.id}>
                    {p.name} ({p.id})
                  </option>
                ))}
              </select>

              <button
                type="button"
                onClick={openRenameForm}
                disabled={!launchProfile || playerBusy || gameState.running}
                className="fluent-btn-secondary h-7 px-2.5 rounded-[6px] text-[12px] font-medium flex items-center gap-1 disabled:opacity-40"
              >
                <Pencil className="w-3 h-3" />
                {t.player.renameBtn}
              </button>

              <button
                type="button"
                onClick={() => {
                  setShowNewPlayerForm((v) => !v);
                  setShowRenameForm(false);
                }}
                disabled={playerBusy || gameState.running}
                className="fluent-btn-secondary h-7 px-2.5 rounded-[6px] text-[12px] font-medium flex items-center gap-1 disabled:opacity-40"
              >
                <UserPlus className="w-3 h-3 text-[var(--accent)]" />
                {t.player.newPlayerBtn}
              </button>

              <button
                type="button"
                onClick={() => onNavigate("settings:player")}
                className="text-[12px] font-medium text-[var(--accent-text)] hover:underline flex items-center gap-0.5 px-1.5 h-7"
              >
                {t.player.managePlayersBtn}
                <ArrowUpRight className="w-3.5 h-3.5" />
              </button>
            </div>
          </div>

          {/* Quick Rename Display Name Inline Bar */}
          {showRenameForm && launchProfile && (
            <div className="pt-2.5 border-t border-[var(--border-subtle)] space-y-1.5">
              <div className="flex flex-wrap items-center gap-2">
                <span className="text-[12px] font-medium text-[var(--text-secondary)]">
                  {t.player.renameTitle} ({launchProfile.id}):
                </span>
                <input
                  value={renameDraft}
                  maxLength={MAX_PLAYER_UTF16_LEN}
                  onChange={(e) => setRenameDraft(e.target.value)}
                  onKeyDown={(e) => e.key === "Enter" && submitRename()}
                  placeholder={t.player.displayNamePlaceholder}
                  className="fluent-input h-7 px-2.5 text-[12px] w-52"
                />
                <button
                  type="button"
                  onClick={submitRename}
                  disabled={playerBusy || gameState.running || !trimmedRename || renameTooLong}
                  className="fluent-btn-primary h-7 px-3 rounded-[6px] text-[12px] font-medium flex items-center gap-1 disabled:opacity-40"
                >
                  <Check className="w-3 h-3" />
                  {playerBusy ? t.player.saving : t.player.saveDisplayName}
                </button>
                <button
                  type="button"
                  onClick={() => setShowRenameForm(false)}
                  className="fluent-btn-secondary h-7 px-2 rounded-[6px] text-[12px] flex items-center"
                >
                  <X className="w-3.5 h-3.5" />
                </button>
              </div>
              {renameTooLong && (
                <div className="text-[11px] text-[var(--danger-text)] flex items-center gap-1.5 font-medium">
                  <AlertTriangle className="w-3.5 h-3.5 shrink-0" />
                  <span>{t.player.errDisplayNameTooLong}</span>
                </div>
              )}
              <div className="text-[11px] text-[var(--text-tertiary)]">
                {t.player.folderIdVsDisplayNameNote}
              </div>
            </div>
          )}

          {/* Inline + New Player Form */}
          {showNewPlayerForm && (
            <div className="pt-2.5 border-t border-[var(--border-subtle)] space-y-2">
              <div className="flex flex-wrap items-end gap-2.5">
                <div className="space-y-1">
                  <label className="block text-[11px] font-medium text-[var(--text-secondary)]">
                    {t.player.playerIdLabel}
                  </label>
                  <input
                    value={newPlayerId}
                    maxLength={MAX_PLAYER_UTF16_LEN}
                    onChange={(e) => setNewPlayerId(e.target.value)}
                    placeholder={t.player.playerIdPlaceholder}
                    className="fluent-input h-7 px-2.5 text-[12px] font-mono w-40"
                  />
                </div>
                <div className="space-y-1">
                  <label className="block text-[11px] font-medium text-[var(--text-secondary)]">
                    {t.player.displayNameLabel}
                  </label>
                  <input
                    value={newDisplayName}
                    maxLength={MAX_PLAYER_UTF16_LEN}
                    onChange={(e) => setNewDisplayName(e.target.value)}
                    onKeyDown={(e) => e.key === "Enter" && submitCreatePlayer()}
                    placeholder={t.player.displayNamePlaceholder}
                    className="fluent-input h-7 px-2.5 text-[12px] w-48"
                  />
                </div>
                <div className="flex items-center gap-2 h-7 px-1">
                  <ToggleSwitch
                    checked={activateNewPlayer}
                    onChange={setActivateNewPlayer}
                    label={t.player.activateOnCreate}
                  />
                  <span className="text-[12px] text-[var(--text-secondary)]">
                    {t.player.activateOnCreate}
                  </span>
                </div>
                <div className="flex items-center gap-1.5">
                  <button
                    type="button"
                    onClick={submitCreatePlayer}
                    disabled={
                      playerBusy ||
                      gameState.running ||
                      !trimmedNewId ||
                      newIdDuplicate ||
                      newIdInvalid ||
                      newIdReserved ||
                      newIdTooLong ||
                      newDisplayNameTooLong
                    }
                    className="fluent-btn-primary h-7 px-3 rounded-[6px] text-[12px] font-medium flex items-center gap-1 disabled:opacity-40"
                  >
                    <Plus className="w-3.5 h-3.5" />
                    {playerBusy ? t.player.creating : t.player.createAction}
                  </button>
                  <button
                    type="button"
                    onClick={() => setShowNewPlayerForm(false)}
                    className="fluent-btn-secondary h-7 px-2.5 rounded-[6px] text-[12px]"
                  >
                    {t.player.cancel}
                  </button>
                </div>
              </div>
              {(newIdDuplicate ||
                newIdInvalid ||
                newIdReserved ||
                newIdTooLong ||
                newDisplayNameTooLong) && (
                <div className="text-[11px] text-[var(--danger-text)] flex items-center gap-1.5 font-medium">
                  <AlertTriangle className="w-3.5 h-3.5 shrink-0" />
                  <span>
                    {newIdInvalid
                      ? t.player.errInvalidId
                      : newIdReserved
                        ? t.player.errReservedId
                        : newIdTooLong
                          ? t.player.errIdTooLong
                          : newDisplayNameTooLong
                            ? t.player.errDisplayNameTooLong
                            : t.player.errDuplicateId}
                  </span>
                </div>
              )}
              <div className="text-[11px] text-[var(--text-tertiary)]">
                {t.player.scoresUntouchedNote}
              </div>
            </div>
          )}
        </section>

        {/* Hero Launch Card — clear primary focal point */}
        <section className="surface-card p-5">
          <div className="flex flex-wrap items-center justify-between gap-4">
            <div className="min-w-0 space-y-1">
              <div className="flex items-center gap-2 flex-wrap">
                <span className="text-[17px] font-semibold text-[var(--text-primary)] tracking-[-0.01em]">
                  {selectedCoreInfo?.displayName || instance.selectedCoreJar || t.play.noCoreJar}
                </span>
                {selectedCoreInfo && (
                  <Badge tone={VARIANT_TONE[selectedCoreInfo.variant] || "neutral"}>
                    {selectedCoreInfo.variant}
                  </Badge>
                )}
              </div>
              <div className="text-[12px] text-[var(--text-secondary)] flex flex-wrap items-center gap-x-3 gap-y-1 tabular-nums">
                <span className="font-mono text-[var(--text-tertiary)]">
                  {instance.selectedCoreJar || "—"}
                </span>
                <span>·</span>
                <span>
                  {enabledModCount} Mod(s) · {enabledIrCount} IR(s) · {instance.jvmMaxMemMb} MB
                </span>
              </div>
            </div>

            <div className="flex items-center gap-2 shrink-0">
              {gameState.running ? (
                <button
                  onClick={onStop}
                  className="h-10 px-5 rounded-[8px] bg-[#c42b1c] hover:bg-[#a92316] text-white font-medium text-[13px] flex items-center gap-2 shadow-sm transition"
                >
                  <Square className="w-3.5 h-3.5 fill-current" />
                  {t.app.stopGame} (PID {gameState.pid})
                </button>
              ) : (
                <>
                  <button
                    onClick={() => onLaunch("config")}
                    disabled={!instance.selectedCoreJar}
                    title={t.play.launchNativeHint}
                    className="fluent-btn-secondary h-10 px-4 rounded-[8px] font-medium text-[13px] flex items-center gap-2 disabled:opacity-40"
                  >
                    <Sliders className="w-4 h-4 text-[var(--text-secondary)]" />
                    {t.play.launchNativeConfig}
                  </button>
                  <button
                    onClick={() => onLaunch("play")}
                    disabled={!instance.selectedCoreJar}
                    title={t.play.launchDirectHint}
                    className="fluent-btn-primary h-10 px-6 rounded-[8px] font-semibold text-[13px] flex items-center gap-2 disabled:opacity-40"
                  >
                    <Play className="w-4 h-4 fill-current" />
                    {t.play.launchDirect}
                  </button>
                </>
              )}
            </div>
          </div>

          {/* Subtle Quick Presets strip inside Launch Card */}
          <div className="mt-4 pt-3.5 border-t border-[var(--border-subtle)] flex flex-wrap items-center justify-between gap-2.5">
            <div className="flex flex-wrap items-center gap-1.5 min-w-0">
              <span className="text-[12px] text-[var(--text-tertiary)] flex items-center gap-1 mr-1">
                <Bookmark className="w-3.5 h-3.5" />
                {t.play.presets}:
              </span>
              {instance.presets.map((p) => {
                const active = instance.activePresetId === p.id;
                return (
                  <div
                    key={p.id}
                    className={`inline-flex items-center rounded-[6px] border text-[12px] overflow-hidden transition ${
                      active
                        ? "bg-[var(--accent-soft)] border-[var(--accent-border)] text-[var(--accent-text)] font-medium"
                        : "bg-[var(--bg-surface-subtle)] border-[var(--border-subtle)] text-[var(--text-secondary)] hover:border-[var(--border-default)]"
                    }`}
                  >
                    <button onClick={() => applyPreset(p)} className="px-2.5 py-1">
                      {p.name}
                    </button>
                    <button
                      onClick={() => deletePreset(p.id)}
                      className="pr-1.5 pl-0.5 py-1 opacity-55 hover:opacity-100 hover:text-[var(--danger-text)]"
                    >
                      <Trash2 className="w-3 h-3" />
                    </button>
                  </div>
                );
              })}

              <div className="inline-flex items-center gap-1">
                <input
                  value={presetName}
                  onChange={(e) => setPresetName(e.target.value)}
                  onKeyDown={(e) => e.key === "Enter" && savePreset()}
                  placeholder={t.play.presetNamePlaceholder}
                  className="fluent-input h-7 px-2.5 text-[12px] w-44"
                />
                <button
                  onClick={savePreset}
                  disabled={!presetName.trim() || !instance.selectedCoreJar}
                  className="fluent-btn-secondary h-7 px-2.5 rounded-[6px] text-[12px] font-medium flex items-center gap-1 disabled:opacity-40"
                >
                  <Plus className="w-3.5 h-3.5" />
                  {t.play.saveCurrentPreset}
                </button>
              </div>
            </div>

            {scan && scan.batFiles.length > 0 && (
              <button
                onClick={() => setShowBatModal(true)}
                className="text-[12px] font-medium text-[var(--accent-text)] hover:underline flex items-center gap-1 shrink-0"
              >
                <FileCode2 className="w-3.5 h-3.5" />
                {t.play.importBat} ({scan.batFiles.length})
              </button>
            )}
          </div>
        </section>

        {/* beatoraja-perf Quick Toggles & Active Status Bar */}
        <section>
          <SectionTitle
            right={
              <button
                onClick={() => onNavigate("runtime")}
                className="text-[12px] font-medium text-[var(--accent-text)] hover:underline flex items-center gap-0.5"
              >
                {t.play.managePerf}
                <ArrowUpRight className="w-3.5 h-3.5" />
              </button>
            }
          >
            {t.play.perfQuickTitle}
          </SectionTitle>

          <div className="surface-card p-3.5 space-y-2.5">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <span className="text-[11px] text-[var(--text-secondary)] flex items-center gap-1.5">
                <Zap className="w-3.5 h-3.5 text-[var(--accent)] shrink-0" />
                <span>{t.play.perfQuickDesc}</span>
              </span>
              <div className="flex flex-wrap items-center gap-1.5">
                {!hasAnyPerfFlag ? (
                  <Badge tone="neutral">{t.play.perfDefaultStatus}</Badge>
                ) : (
                  <>
                    {(perfOverrides.wasapiMode || wasapiMode !== "off") && (
                      <Badge
                        tone={
                          perfOverrides.wasapiMode
                            ? "warn"
                            : wasapiMode === "exclusive"
                            ? "warn"
                            : "accent"
                        }
                        className="font-mono text-[10px]"
                        title={perfOverrides.wasapiMode ?? undefined}
                      >
                        {perfOverrides.wasapiMode ||
                          `-Dbeatoraja.wasapiMode=${wasapiMode}`}
                      </Badge>
                    )}
                    {(perfOverrides.windowsRawKeyboard || windowsRawKeyboard) && (
                      <Badge
                        tone={perfOverrides.windowsRawKeyboard ? "warn" : "accent"}
                        className="font-mono text-[10px]"
                        title={perfOverrides.windowsRawKeyboard ?? undefined}
                      >
                        {perfOverrides.windowsRawKeyboard ||
                          "-Dbeatoraja.windowsRawKeyboard=true"}
                      </Badge>
                    )}
                    {(perfOverrides.audioDiagnostics || audioDiagnostics) && (
                      <Badge
                        tone={perfOverrides.audioDiagnostics ? "warn" : "accent"}
                        className="font-mono text-[10px]"
                        title={perfOverrides.audioDiagnostics ?? undefined}
                      >
                        {perfOverrides.audioDiagnostics ||
                          "-Dbeatoraja.audioDiagnostics=true"}
                      </Badge>
                    )}
                  </>
                )}
              </div>
            </div>

            <div className="grid grid-cols-1 md:grid-cols-3 gap-2.5">
              {/* WASAPI Audio Mode */}
              <div
                className={`rounded-[8px] border px-3 py-2 flex items-center justify-between gap-2 transition ${
                  perfOverrides.wasapiMode
                    ? "bg-[var(--warn-bg)]/45 border-[var(--warn-border)]"
                    : wasapiMode === "exclusive"
                    ? "bg-[var(--warn-bg)]/45 border-[var(--warn-border)]"
                    : wasapiMode === "shared-lowlatency"
                    ? "bg-[var(--accent-soft)]/35 border-[var(--accent-border)]"
                    : "bg-[var(--bg-surface-subtle)]/70 border-[var(--border-subtle)]"
                }`}
              >
                <div className="flex items-center gap-2 min-w-0">
                  <Volume2
                    className={`w-4 h-4 shrink-0 ${
                      wasapiMode !== "off"
                        ? "text-[var(--accent)]"
                        : "text-[var(--text-tertiary)]"
                    }`}
                  />
                  <div className="min-w-0">
                    <div className="text-[12px] font-medium text-[var(--text-primary)] truncate">
                      {t.play.wasapiShort}
                    </div>
                    {perfOverrides.wasapiMode && (
                      <div
                        className="text-[10px] text-[var(--warn-text)] truncate"
                        title={perfOverrides.wasapiMode}
                      >
                        {t.runtime.overriddenByCustomJvm}
                      </div>
                    )}
                  </div>
                </div>
                <select
                  value={wasapiMode}
                  onChange={(e) => {
                    const next = e.target.value as WasapiMode;
                    if (next === wasapiMode) return;
                    onUpdateInstance({ ...instance, wasapiMode: next });
                  }}
                  aria-label={t.runtime.wasapiMode}
                  className="fluent-input h-7 px-2 text-[11px] font-medium max-w-[165px] shrink-0"
                >
                  <option value="off">{t.runtime.wasapiOff}</option>
                  <option value="shared-lowlatency">shared-lowlatency</option>
                  <option value="exclusive">exclusive</option>
                </select>
              </div>

              {/* Windows Raw Keyboard */}
              <div
                className={`rounded-[8px] border px-3 py-2 flex items-center justify-between gap-2 transition ${
                  perfOverrides.windowsRawKeyboard
                    ? "bg-[var(--warn-bg)]/45 border-[var(--warn-border)]"
                    : windowsRawKeyboard
                    ? "bg-[var(--accent-soft)]/35 border-[var(--accent-border)]"
                    : "bg-[var(--bg-surface-subtle)]/70 border-[var(--border-subtle)]"
                }`}
              >
                <div className="flex items-center gap-2 min-w-0">
                  <Keyboard
                    className={`w-4 h-4 shrink-0 ${
                      windowsRawKeyboard
                        ? "text-[var(--accent)]"
                        : "text-[var(--text-tertiary)]"
                    }`}
                  />
                  <div className="min-w-0">
                    <div className="text-[12px] font-medium text-[var(--text-primary)] truncate">
                      {t.play.rawKeyboardShort}
                    </div>
                    <div
                      className={`text-[10px] truncate ${
                        perfOverrides.windowsRawKeyboard
                          ? "text-[var(--warn-text)]"
                          : "text-[var(--text-tertiary)]"
                      }`}
                      title={
                        perfOverrides.windowsRawKeyboard ??
                        t.runtime.windowsRawKeyboardDetail
                      }
                    >
                      {perfOverrides.windowsRawKeyboard
                        ? t.runtime.overriddenByCustomJvm
                        : t.play.rawKeyboardHint}
                    </div>
                  </div>
                </div>
                <ToggleSwitch
                  checked={windowsRawKeyboard}
                  onChange={(v) =>
                    onUpdateInstance({ ...instance, windowsRawKeyboard: v })
                  }
                  label={t.runtime.windowsRawKeyboard}
                />
              </div>

              {/* Audio Clock Drift Diagnostics */}
              <div
                className={`rounded-[8px] border px-3 py-2 flex items-center justify-between gap-2 transition ${
                  perfOverrides.audioDiagnostics
                    ? "bg-[var(--warn-bg)]/45 border-[var(--warn-border)]"
                    : audioDiagnostics
                    ? "bg-[var(--accent-soft)]/35 border-[var(--accent-border)]"
                    : "bg-[var(--bg-surface-subtle)]/70 border-[var(--border-subtle)]"
                }`}
              >
                <div className="flex items-center gap-2 min-w-0">
                  <Activity
                    className={`w-4 h-4 shrink-0 ${
                      audioDiagnostics
                        ? "text-[var(--accent)]"
                        : "text-[var(--text-tertiary)]"
                    }`}
                  />
                  <div className="min-w-0">
                    <div className="text-[12px] font-medium text-[var(--text-primary)] truncate">
                      {t.play.audioDiagShort}
                    </div>
                    <div
                      className={`text-[10px] truncate ${
                        perfOverrides.audioDiagnostics
                          ? "text-[var(--warn-text)]"
                          : "text-[var(--text-tertiary)]"
                      }`}
                      title={
                        perfOverrides.audioDiagnostics ??
                        t.runtime.audioDiagnosticsDetail
                      }
                    >
                      {perfOverrides.audioDiagnostics
                        ? t.runtime.overriddenByCustomJvm
                        : t.play.audioDiagHint}
                    </div>
                  </div>
                </div>
                <ToggleSwitch
                  checked={audioDiagnostics}
                  onChange={(v) =>
                    onUpdateInstance({ ...instance, audioDiagnostics: v })
                  }
                  label={t.runtime.audioDiagnostics}
                />
              </div>
            </div>

            {wasapiMode === "exclusive" && !perfOverrides.wasapiMode && (
              <div className="text-[11px] text-[var(--warn-text)] font-medium px-0.5">
                {t.runtime.wasapiExclusiveNote}
              </div>
            )}
          </div>
        </section>

        {/* Core Versions Grid */}
        <section>
          <SectionTitle
            right={
              <span className="text-[12px] text-[var(--text-tertiary)] tabular-nums">
                {scan?.coreJars.length ?? 0} {t.play.coreCount}
              </span>
            }
          >
            {t.play.coreVersion}
          </SectionTitle>

          {!scan || scan.coreJars.length === 0 ? (
            <div className="surface-card p-4 text-[13px] text-[var(--warn-text)] bg-[var(--warn-bg)] border border-[var(--warn-border)]">
              {t.play.noCoreJar}
            </div>
          ) : (
            <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-2.5">
              {scan.coreJars.map((jar) => {
                const selected = instance.selectedCoreJar === jar.relPath;
                return (
                  <button
                    key={jar.relPath}
                    onClick={() => selectCore(jar.relPath)}
                    className={`relative text-left p-3 rounded-[10px] border transition-all ${
                      selected
                        ? "bg-[var(--accent-soft)]/35 border-[var(--accent)] shadow-[0_1px_3px_rgba(0,103,192,0.1)]"
                        : "bg-[var(--bg-surface)] border-[var(--border-subtle)] hover:border-[var(--border-strong)] shadow-[0_1px_2px_rgba(15,23,42,0.03)]"
                    }`}
                  >
                    {selected && (
                      <span className="absolute left-0 top-3 bottom-3 w-[3px] rounded-r-full bg-[var(--accent)]" />
                    )}
                    <div className="flex items-center justify-between gap-2 mb-1">
                      <span className="text-[13px] font-semibold text-[var(--text-primary)] truncate">
                        {jar.displayName}
                      </span>
                      <Badge tone={VARIANT_TONE[jar.variant] || "neutral"}>
                        {jar.variant}
                      </Badge>
                    </div>
                    <div className="text-[11px] font-mono text-[var(--text-tertiary)] truncate">
                      {jar.fileName}
                    </div>
                    <div className="text-[11px] text-[var(--text-tertiary)] mt-2 flex items-center justify-between tabular-nums">
                      <span>{(jar.sizeBytes / 1024 / 1024).toFixed(1)} MB</span>
                      <span>{jar.modifiedAt}</span>
                    </div>
                  </button>
                );
              })}
            </div>
          )}
        </section>

        {/* Decoupled Loadout: Mods / Agents + IR Plugins */}
        <div className="grid grid-cols-1 min-[960px]:grid-cols-2 gap-3">
          {/* Mods / Agents List */}
          <section>
            <SectionTitle
              right={
                <button
                  onClick={() => onNavigate("mods")}
                  className="text-[12px] font-medium text-[var(--accent-text)] hover:underline flex items-center gap-0.5"
                >
                  {t.play.manageMods}
                  <ArrowUpRight className="w-3.5 h-3.5" />
                </button>
              }
            >
              {t.play.quickMods} ({enabledModCount}/{instance.mods.length})
            </SectionTitle>

            <div className="surface-card overflow-hidden">
              {instance.mods.length === 0 ? (
                <div className="p-6 text-center text-[12px] text-[var(--text-tertiary)]">
                  {t.play.noModsFound}
                </div>
              ) : (
                <div className="divide-y divide-[var(--border-subtle)]">
                  {instance.mods.map((m) => (
                    <div
                      key={m.id}
                      className="px-3.5 py-2.5 flex items-center justify-between gap-3 hover:bg-[var(--bg-surface-subtle)]/70 transition-colors"
                    >
                      <div className="flex items-center gap-2.5 min-w-0">
                        <Puzzle
                          className={`w-4 h-4 shrink-0 ${
                            m.enabled
                              ? "text-[var(--accent)]"
                              : "text-[var(--text-tertiary)]"
                          }`}
                        />
                        <div className="min-w-0">
                          <div className="text-[13px] font-medium text-[var(--text-primary)] truncate flex items-center gap-1.5">
                            <span className="truncate">{m.name}</span>
                            {m.version && (
                              <span className="text-[11px] font-mono text-[var(--text-tertiary)] shrink-0">
                                {m.version}
                              </span>
                            )}
                          </div>
                          <div className="text-[11px] font-mono text-[var(--text-tertiary)] truncate">
                            {m.jarPath}
                          </div>
                        </div>
                      </div>
                      <ToggleSwitch
                        checked={m.enabled}
                        onChange={() => toggleMod(m.id)}
                        label={m.name}
                      />
                    </div>
                  ))}
                </div>
              )}
            </div>
          </section>

          {/* IR Plugins List */}
          <section>
            <SectionTitle
              right={
                <button
                  onClick={() => onNavigate("ir")}
                  className="text-[12px] font-medium text-[var(--accent-text)] hover:underline flex items-center gap-0.5"
                >
                  {t.play.manageIr}
                  <ArrowUpRight className="w-3.5 h-3.5" />
                </button>
              }
            >
              {t.play.quickIr} ({enabledIrCount}/{scan?.irPlugins.length ?? 0})
            </SectionTitle>

            <div className="surface-card overflow-hidden">
              {!scan || scan.irPlugins.length === 0 ? (
                <div className="p-6 text-center text-[12px] text-[var(--text-tertiary)]">
                  {t.play.noIrFound}
                </div>
              ) : (
                <div className="divide-y divide-[var(--border-subtle)]">
                  {scan.irPlugins.map((ir) => {
                    const enabled = instance.enabledIrPaths.includes(ir.relPath);
                    return (
                      <div
                        key={ir.relPath}
                        className="px-3.5 py-2.5 flex items-center justify-between gap-3 hover:bg-[var(--bg-surface-subtle)]/70 transition-colors"
                      >
                        <div className="flex items-center gap-2.5 min-w-0">
                          <Globe
                            className={`w-4 h-4 shrink-0 ${
                              enabled
                                ? "text-[var(--success-text)]"
                                : "text-[var(--text-tertiary)]"
                            }`}
                          />
                          <div className="min-w-0">
                            <div className="text-[13px] font-medium text-[var(--text-primary)] flex items-center gap-1.5">
                              <span>{ir.irName}</span>
                              {ir.isRenamedDisabled && (
                                <Badge tone="warn">.jarr</Badge>
                              )}
                            </div>
                            <div className="text-[11px] font-mono text-[var(--text-tertiary)] truncate">
                              {ir.relPath}
                            </div>
                          </div>
                        </div>
                        <ToggleSwitch
                          checked={enabled}
                          onChange={() => toggleIr(ir.relPath)}
                          label={ir.irName}
                        />
                      </div>
                    );
                  })}
                </div>
              )}
            </div>
          </section>
        </div>

        {/* Collapsible Secondary Utilities (keeps Launchpad calm and uncluttered) */}
        <div className="space-y-2.5 pb-4">
          <ExpanderCard
            icon={<Disc3 className="w-4 h-4" />}
            title={t.play.quickBms}
            subtitle={t.play.quickBmsDesc}
            open={showBmsExpander}
            onToggle={() => setShowBmsExpander((v) => !v)}
          >
            <div className="flex flex-wrap items-center gap-2">
              <input
                value={bmsPath}
                onChange={(e) => setBmsPath(e.target.value)}
                placeholder="C:\Games\beatoraja\songs\...\chart.bms"
                className="fluent-input flex-1 min-w-[240px] h-8 px-3 text-[12px] font-mono"
              />
              <button
                onClick={pickBmsFile}
                className="fluent-btn-secondary h-8 px-3 rounded-[6px] text-[12px] font-medium flex items-center gap-1.5"
              >
                <FolderOpen className="w-3.5 h-3.5" />
                {t.play.pickBms}
              </button>
              <button
                disabled={!bmsPath.trim() || gameState.running}
                onClick={() => onLaunch("bms", bmsPath)}
                className="fluent-btn-primary h-8 px-3.5 rounded-[6px] text-[12px] font-medium disabled:opacity-40"
              >
                {t.play.bmsPlay}
              </button>
              <button
                disabled={!bmsPath.trim() || gameState.running}
                onClick={() => onLaunch("autoplay", bmsPath)}
                className="fluent-btn-secondary h-8 px-3 rounded-[6px] text-[12px] font-medium disabled:opacity-40"
              >
                {t.play.bmsAuto}
              </button>
              <button
                disabled={!bmsPath.trim() || gameState.running}
                onClick={() => onLaunch("practice", bmsPath)}
                className="fluent-btn-secondary h-8 px-3 rounded-[6px] text-[12px] font-medium disabled:opacity-40"
              >
                {t.play.bmsPractice}
              </button>
            </div>
          </ExpanderCard>

          <ExpanderCard
            icon={<Terminal className="w-4 h-4" />}
            title={t.play.cmdPreview}
            open={showCmdExpander}
            onToggle={() => setShowCmdExpander((v) => !v)}
            right={
              showCmdExpander && (
                <button
                  onClick={copyCommand}
                  className="fluent-btn-secondary h-7 px-2.5 rounded-[6px] text-[11px] font-medium flex items-center gap-1"
                >
                  {copiedCmd ? (
                    <Check className="w-3 h-3 text-[var(--success-text)]" />
                  ) : (
                    <Copy className="w-3 h-3" />
                  )}
                  {t.play.copyCmd}
                </button>
              )
            }
          >
            <pre className="bg-[var(--bg-surface)] border border-[var(--border-subtle)] rounded-[7px] p-3 text-[11px] font-mono text-[var(--text-secondary)] whitespace-pre-wrap break-all select-all leading-relaxed">
              {cmdPreview}
            </pre>
          </ExpanderCard>
        </div>
      </div>

      {/* .bat Import Modal */}
      {showBatModal && scan && (
        <div className="fixed inset-0 bg-slate-900/35 backdrop-blur-[2px] z-50 flex items-center justify-center p-4">
          <div
            style={{ boxShadow: "var(--shadow-popover)" }}
            className="bg-[var(--bg-surface)] border border-[var(--border-default)] rounded-[12px] max-w-2xl w-full max-h-[80vh] flex flex-col overflow-hidden"
          >
            <div className="px-5 py-4 border-b border-[var(--border-subtle)] flex items-center justify-between">
              <div>
                <h3 className="text-[15px] font-semibold text-[var(--text-primary)]">
                  {t.play.importBatTitle}
                </h3>
                <p className="text-[12px] text-[var(--text-secondary)] mt-0.5">
                  {t.play.importBatDesc}
                </p>
              </div>
              <button
                onClick={() => setShowBatModal(false)}
                className="w-7 h-7 rounded-md hover:bg-[var(--bg-surface-hover)] text-[var(--text-secondary)] flex items-center justify-center"
              >
                ✕
              </button>
            </div>
            <div className="flex-1 overflow-y-auto p-4 space-y-2.5 bg-[var(--bg-canvas)]">
              {scan.batFiles.map((bat) => (
                <div
                  key={bat.fileName}
                  className="surface-card p-3.5 flex items-center justify-between gap-4"
                >
                  <div className="min-w-0">
                    <div className="text-[13px] font-semibold font-mono text-[var(--text-primary)]">
                      {bat.fileName}
                    </div>
                    <div className="text-[11px] text-[var(--text-secondary)] flex flex-wrap gap-x-3 gap-y-0.5 font-mono mt-1">
                      {bat.coreJar && <span>Core: {bat.coreJar}</span>}
                      {bat.agentJars.length > 0 && (
                        <span>Agents: {bat.agentJars.join(", ")}</span>
                      )}
                      {bat.maxMemMb && <span>-Xmx{bat.maxMemMb}M</span>}
                    </div>
                  </div>
                  <button
                    onClick={() => importBat(bat)}
                    className="fluent-btn-primary h-8 px-3 rounded-[6px] text-[12px] font-medium shrink-0"
                  >
                    {t.play.applyBat}
                  </button>
                </div>
              ))}
            </div>
          </div>
        </div>
      )}
    </div>
  );
};
