import React, { useEffect, useState } from "react";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import {
  Activity, AlertTriangle, ArrowUpRight, Bookmark, Check, ChevronDown, ChevronRight,
  Copy, Cpu, Disc3, FileCode2, FolderOpen, Globe, Keyboard, Layers, LoaderCircle,
  Pencil, Play, Plus, Puzzle, ShieldCheck, Sliders, Square, Terminal, Trash2,
  User, UserPlus, Volume2, X,
} from "lucide-react";
import { LauncherDialog } from "../components/LauncherShell";
import { TrackArtwork } from "../components/TrackArtwork";
import { launcherCopy } from "../i18n/launcher";
import { api } from "../api";
import { useCoreCapabilities } from "../hooks/useCoreCapabilities";
import {
  Badge,
  ToggleSwitch,
} from "../components/ui";
import type { BadgeTone } from "../components/ui";
import type { Translations } from "../i18n";
import {
  coreKey,
  getPerfFlagOverrides,
  normalizeWasapiMode,
  resolveCoreFile,
  type BatImportSuggestion,
  type GameInstance,
  type Language,
  type GameScanResult,
  type GameStateEvent,
  type LaunchPreset,
  type WasapiMode,
} from "../types";

interface Props {
  language: Language;
  scanning: boolean;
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
  onUpdateInstance: (next: GameInstance) => Promise<boolean>;
  onLaunch: (mode: string, bmsFile?: string) => Promise<boolean>;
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
  language,
  scanning,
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
  const c = launcherCopy[language];
  type Panel = "core" | "player" | "preset" | "addons" | "chart" | "command" | "bat";
  const [panel, setPanel] = useState<Panel | null>(null);
  const [launching, setLaunching] = useState(false);
  const [pendingDelete, setPendingDelete] = useState<string | null>(null);
  const [previewError, setPreviewError] = useState(false);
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
    if (panel !== "command") return;
    let ignore = false;
    setCmdPreview("");
    setPreviewError(false);
    api.getCommandPreview(instance.id, "play")
      .then(command => { if (!ignore) setCmdPreview(command); })
      .catch(error => {
        if (!ignore) {
          setPreviewError(true);
          setCmdPreview(String(error));
        }
      });
    return () => { ignore = true; };
  }, [panel, instance]);

  const activeRuntime =
    scan?.runtimes.find((r) => r.source === instance.runtimeMode && r.exists);

  const coreFile = resolveCoreFile(instance.gameDir, instance.selectedCoreJar || "");
  const selectedKey = coreKey(coreFile);
  const selectedCoreInfo = scan?.coreJars.find(
    jar => coreKey(resolveCoreFile(instance.gameDir, jar.relPath)) === selectedKey
  );
  const [extraCore, setExtraCore] = useState<{ file: string; exists: boolean } | null>(null);
  useEffect(() => {
    if (!coreFile || selectedCoreInfo || scanning || !scan) {
      setExtraCore(null);
      return;
    }
    let cancelled = false;
    api.pathExists(coreFile)
      .then(exists => { if (!cancelled) setExtraCore({ file: coreFile, exists }); })
      .catch(() => { if (!cancelled) setExtraCore(null); });
    return () => { cancelled = true; };
  }, [coreFile, selectedCoreInfo, scanning, scan]);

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
    return onUpdateInstance({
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
    const saved = await onUpdateInstance({
      ...instance,
      presets: [...instance.presets, preset],
      activePresetId: preset.id,
    });
    if (!saved) return;
    setPresetName("");
    notify(t.app.saved);
  };

  const applyPreset = async (preset: LaunchPreset) => {
    const nextMods = instance.mods.map((m) => ({
      ...m,
      enabled: preset.enabledModIds.includes(m.id),
    }));
    return onUpdateInstance({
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

    const imported = await onUpdateInstance({
      ...instance,
      selectedCoreJar: coreJar || instance.selectedCoreJar,
      mods: nextMods,
      jvmMaxMemMb: preset.jvmMaxMemMb,
      presets: [...instance.presets, preset],
      activePresetId: preset.id,
    });
    if (!imported) return;
    setPanel(null);
    notify(`${t.app.saved}: ${preset.name}`);
  };

  const pickBmsFile = async () => {
    try {
      const selected = await openDialog({
        multiple: false,
        filters: [{ name: "BMS Chart", extensions: ["bms", "bme", "bml", "pms", "bmson"] }],
      });
      if (typeof selected === "string") setBmsPath(selected);
    } catch (error) {
      notify(String(error), true);
    }
  };

  const copyCommand = async () => {
    try {
      await navigator.clipboard.writeText(cmdPreview);
      setCopiedCmd(true);
      setTimeout(() => setCopiedCmd(false), 1500);
    } catch (error) {
      notify(String(error), true);
    }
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
      setPanel(null);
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
  const { capabilities: caps } = useCoreCapabilities(
    instance.gameDir,
    instance.selectedCoreJar,
    scan
  );
  const showQuickPerf =
    caps.wasapiMode || caps.windowsRawKeyboard || caps.audioDiagnostics;

  const currentPreset = instance.presets.find(p => p.id === instance.activePresetId);
  // Missing metadata alone must not disable a valid custom path outside scan coverage.
  const available = Boolean(coreFile) && !(extraCore?.file === coreFile && !extraCore.exists);
  const busy = playerBusy || launching;
  const running = gameState.running;
  const playerName = launchProfile?.name || launchPlayerId || c.noSelection;
  const versionName = selectedCoreInfo?.displayName || instance.selectedCoreJar || c.noGame;
  const nameParts = versionName.match(/^(.+?)\s+((?:pre|v)?\d+\.\d+[^\s]*)$/i);
  const title = nameParts?.[1] || versionName;
  const version = nameParts?.[2];
  const modes = { off: c.normal, "shared-lowlatency": c.shared, exclusive: c.exclusive };
  const titles = {
    core: t.play.coreVersion, player: showNewPlayerForm ? t.player.createPlayerTitle : showRenameForm ? t.player.renameTitle : t.player.switchLaunchPlayer,
    preset: c.presets,
    addons: c.loadout, chart: t.play.quickBms, command: t.play.cmdPreview, bat: t.play.importBatTitle,
  };
  const issue = newIdInvalid ? t.player.errInvalidId : newIdReserved ? t.player.errReservedId
    : newIdTooLong ? t.player.errIdTooLong : newDisplayNameTooLong ? t.player.errDisplayNameTooLong
    : newIdDuplicate ? t.player.errDuplicateId : "";
  const close = () => {
    setPanel(null);
    setPendingDelete(null);
    setShowRenameForm(false);
    setShowNewPlayerForm(false);
  };
  const run = async (mode: string, chart?: string) => {
    if (busy || scanning || !available || running) return;
    setLaunching(true);
    try {
      if (await onLaunch(mode, chart)) close();
    } finally {
      setLaunching(false);
    }
  };
  const stop = async () => {
    setLaunching(true);
    try { await onStop(); } finally { setLaunching(false); }
  };
  const override = (arg?: string | null) => arg && (
    <span className="row-note is-warning" title={arg}>{c.userConfig}</span>
  );
  const state = running ? t.app.running : launching ? c.starting :
    scanning ? c.scanning : available ? c.ready : c.unavailable;

  return (
    <div className="launch-scroll">
      <div className="launch-page">
        <section className="launch-cover" aria-label={c.home}>
          <div className="launch-banner">
            <TrackArtwork/>
            <div className="launch-data">
              <div className="banner-kicker">
                <span role="status" className={"ready-state" + (!available && !running ? " inactive" : "")}>
                  {scanning || launching ? <LoaderCircle className="animate-spin" size={13}/> : <i/>}
                  {state}{running && gameState.pid ? " · PID " + gameState.pid : ""}
                </span>
                <span className="banner-rule"/>
                <button type="button" className="version-link" onClick={() => setPanel("core")}
                  aria-haspopup="dialog" title={t.play.coreVersion}>
                  <Layers size={14}/>{c.version}<ChevronDown size={13}/>
                </button>
              </div>
              <div className="title-block">
                <h1 title={versionName}>{title}</h1>
                {version && <span className="release-label">{version}</span>}
              </div>
              <p title={instance.selectedCoreJar || undefined} className="banner-file">
                {instance.selectedCoreJar || t.play.noCoreJar}
              </p>
              <div className="launch-actions">
                {running ? (
                  <button className="launch-action stop-action" type="button" onClick={stop} disabled={busy}>
                    <Square size={15} fill="currentColor"/>{launching ? c.stopping : t.app.stopGame}
                  </button>
                ) : (
                  <>
                    <button type="button" className="launch-action" title={t.play.launchDirectHint}
                      onClick={() => run("play")} disabled={busy || scanning || !available}>
                      <Play size={18} fill="currentColor"/>{launching ? c.starting : c.launch}
                    </button>
                    <button type="button" className="config-action" title={t.play.launchNativeHint}
                      onClick={() => run("config")} disabled={busy || scanning || !available}>
                      <Sliders size={16}/>{c.config}
                    </button>
                  </>
                )}
              </div>
            </div>
          </div>
          <div className="launch-context">
            <button type="button" onClick={() => setPanel("player")} aria-haspopup="dialog">
              <User/>
              <span><small>{c.player}</small><strong title={playerName}>{playerName}</strong></span>
              <ChevronDown/>
            </button>
            <button type="button" onClick={() => setPanel("preset")} aria-haspopup="dialog">
              <Bookmark/>
              <span><small>{c.preset}</small><strong title={currentPreset?.name}>{currentPreset?.name || c.custom}</strong></span>
              <ChevronDown/>
            </button>
            <button type="button" onClick={() => onNavigate("runtime")} title={t.nav.runtime}>
              <Cpu/>
              <span><small>{c.java}</small><strong>
                {activeRuntime ? "Java " + activeRuntime.version + (activeRuntime.hasJavafx ? " FX" : "") : t.runtime.notFound}
                {instance.jvmMaxMemMb >= 512 && <em> · {instance.jvmMaxMemMb} MB</em>}
              </strong></span>
              <ChevronRight/>
            </button>
          </div>
        </section>

        {(activePlayerId && launchPlayerId && activePlayerId !== launchPlayerId) ||
          (launchPlayerId && !launchProfile && scan) ? (
          <button type="button" className="player-alert" onClick={() => setPanel("player")}>
            <AlertTriangle size={15}/>
            {!launchProfile ? t.player.missingLaunchPlayer : t.player.editingDiffersWarning + " · " + activePlayerId}
            <ChevronRight size={14}/>
          </button>
        ) : null}

        <div className={`launch-columns${showQuickPerf ? "" : " is-single"}`}>
          {showQuickPerf && (
            <section className="desk-panel">
              <div className="panel-title"><h2>{c.quick}</h2>
                <button type="button" onClick={() => onNavigate("runtime")}>{c.detailed}<ArrowUpRight/></button>
              </div>
              <div className="panel-rows">
                {caps.wasapiMode && (
                  <div className="panel-row">
                    <Volume2/>
                    <div className="panel-label"><span>{c.labelAudio}</span>{override(perfOverrides.wasapiMode)}
                      {wasapiMode === "exclusive" && !perfOverrides.wasapiMode && <small className="row-note is-warning">{t.runtime.wasapiExclusiveNote}</small>}</div>
                    <label className="mode-select" title={wasapiMode === "exclusive" ? t.runtime.wasapiExclusiveNote : t.runtime.wasapiMode}>
                      <select value={wasapiMode} aria-label={t.runtime.wasapiMode}
                        onChange={e => onUpdateInstance({ ...instance, wasapiMode: e.target.value as WasapiMode })}>
                        <option value="off">{t.runtime.wasapiOff}</option>
                        <option value="shared-lowlatency">{t.runtime.wasapiShared}</option>
                        <option value="exclusive">{t.runtime.wasapiExclusive}</option>
                      </select>
                      <span>{modes[wasapiMode]}</span><ChevronDown size={14}/>
                    </label>
                  </div>
                )}
                {caps.windowsRawKeyboard && (
                  <div className="panel-row" title={t.play.rawKeyboardHint}>
                    <Keyboard/>
                    <div className="panel-label"><span>{c.raw}</span>{override(perfOverrides.windowsRawKeyboard)}</div>
                    <ToggleSwitch label={c.raw} checked={windowsRawKeyboard}
                      onChange={value => onUpdateInstance({ ...instance, windowsRawKeyboard: value })}/>
                  </div>
                )}
                {caps.audioDiagnostics && (
                  <div className="panel-row" title={t.play.audioDiagHint}>
                    <Activity/>
                    <div className="panel-label"><span>{c.diagnostics}</span>{override(perfOverrides.audioDiagnostics)}</div>
                    <ToggleSwitch label={c.diagnostics} checked={audioDiagnostics}
                      onChange={value => onUpdateInstance({ ...instance, audioDiagnostics: value })}/>
                  </div>
                )}
              </div>
            </section>
          )}
          <section className="desk-panel">
            <div className="panel-title"><h2>{c.tools}</h2></div>
            <div className="panel-rows">
              <button type="button" className="panel-row" onClick={() => setPanel("addons")} aria-haspopup="dialog">
                <Puzzle/><span className="panel-label">{c.loadout}</span>
                <span className="addon-count">Mod {enabledModCount} <b>·</b> IR {enabledIrCount}</span><ChevronRight/>
              </button>
              <button type="button" className="panel-row" onClick={() => setPanel("chart")} aria-haspopup="dialog">
                <Disc3/><span className="panel-label">{c.bms}</span><ChevronRight/>
              </button>
              <button type="button" className="panel-row" onClick={() => setPanel("command")} aria-haspopup="dialog">
                <Terminal/><span className="panel-label">{c.commands}</span><ChevronRight/>
              </button>
            </div>
          </section>
        </div>
        <div className="launch-foot">
          <button type="button" onClick={() => onNavigate("runtime")} title={t.play.configGuardDesc}>
            <ShieldCheck size={14}/>{instance.protectConfig ? t.play.configGuardOn : c.protection}
            {!instance.protectConfig && <span className="guard-off">OFF</span>}
          </button>
          {Boolean(scan?.batFiles.length) && (
            <button type="button" onClick={() => setPanel("bat")}><FileCode2 size={14}/>{t.play.importBat}</button>
          )}
        </div>
      </div>

      {panel && (
        <LauncherDialog title={titles[panel]} closeLabel={c.close} onClose={close}
          busy={busy} wide={panel === "core" || panel === "command" || panel === "addons"}>
          {panel === "core" && (
            <div className="choice-list">
              {!scan?.coreJars.length && <p className="dialog-hint">{scanning ? c.scanning : t.play.noCoreJar}</p>}
              {scan?.coreJars.map(jar => {
                const selected = jar === selectedCoreInfo;
                return (
                  <button key={jar.relPath} className="desk-choice" aria-pressed={selected} type="button"
                    disabled={busy} onClick={async () => { if (selected || await selectCore(jar.relPath)) close(); }}>
                    <Layers/>
                    <span className="choice-main">
                      <strong>{jar.displayName} <Badge tone={VARIANT_TONE[jar.variant] || "neutral"}>{jar.variant}</Badge></strong>
                      <code>{jar.relPath}</code>
                      <small>{(jar.sizeBytes / 1048576).toFixed(1)} MB · {jar.modifiedAt}</small>
                    </span>
                    {selected && <Check aria-label={c.selected}/>}
                  </button>
                );
              })}
            </div>
          )}
          {panel === "player" && (
            <>
              {!showNewPlayerForm && !showRenameForm && <div className="choice-list">
                {!players.length && <p className="dialog-hint">{t.player.noPlayers}</p>}
                {launchPlayerId && !launchProfile && <p className="dialog-warning">{t.player.missingLaunchPlayer} · {launchPlayerId}</p>}
                {players.map(p => (
                  <button key={p.id} type="button" className="desk-choice" aria-pressed={p.id === launchPlayerId}
                    disabled={busy || running} onClick={() => p.id === launchPlayerId ? close() : handleSwitchPlayer(p.id)}>
                    <User/>
                    <span className="choice-main">
                      <strong>{p.name || p.id}{p.name && p.name !== p.id && <small> {p.id}</small>}</strong>
                      <small>{p.hasScoreDb ? t.player.scoreDbPresent + " · " + formatScoreDbSize(p.scoreDbSize) : t.player.scoreDbMissing}</small>
                    </span>
                    {p.id === launchPlayerId && <Check aria-label={t.player.isLaunchPlayerBadge}/>}
                  </button>
                ))}
              </div>}
              {!showNewPlayerForm && !showRenameForm && <div className="dialog-actions">
                <button type="button" className="desk-button fluent-btn-secondary" onClick={() => {
                  setShowRenameForm(false);
                  setShowNewPlayerForm(!showNewPlayerForm);
                }} disabled={busy || running}><UserPlus/>{t.player.newPlayerBtn}</button>
                {launchProfile && <button type="button" className="desk-button fluent-btn-secondary"
                  onClick={openRenameForm} disabled={busy || running}><Pencil/>{t.player.renameBtn}</button>}
                <button className="dialog-link" type="button" onClick={() => onNavigate("settings:player")}>
                  {c.manage}<ArrowUpRight size={14}/>
                </button>
              </div>}
              {showRenameForm && launchProfile && (
                <form className="dialog-form" onSubmit={e => { e.preventDefault(); void submitRename(); }}>
                  <label>{t.player.renameTitle} · {launchProfile.id}
                    <input autoFocus className="fluent-input" value={renameDraft} onChange={e => setRenameDraft(e.target.value)}
                      placeholder={t.player.displayNamePlaceholder}/>
                  </label>
                  {renameTooLong && <p role="alert" className="dialog-warning">{t.player.errDisplayNameTooLong}</p>}
                  <p className="dialog-hint">{t.player.folderIdVsDisplayNameNote}</p>
                  <div className="dialog-actions">
                    <button className="desk-button fluent-btn-primary" disabled={busy || running || !trimmedRename || renameTooLong}>
                      {playerBusy ? t.player.saving : t.player.saveDisplayName}
                    </button>
                    <button type="button" className="desk-button fluent-btn-secondary" onClick={() => setShowRenameForm(false)}>{c.cancel}</button>
                  </div>
                </form>
              )}
              {showNewPlayerForm && (
                <form className="dialog-form" onSubmit={e => {e.preventDefault(); void submitCreatePlayer();}}>
                  <label>{t.player.playerIdLabel}
                    <input autoFocus className="fluent-input" value={newPlayerId} onChange={e => setNewPlayerId(e.target.value)}
                      placeholder={t.player.playerIdPlaceholder}/>
                  </label>
                  <label>{t.player.displayNameLabel}
                    <input className="fluent-input" value={newDisplayName} onChange={e => setNewDisplayName(e.target.value)}
                      placeholder={t.player.displayNamePlaceholder}/>
                  </label>
                  {issue && <p role="alert" className="dialog-warning">{issue}</p>}
                  <div className="inline-toggle">
                    {t.player.activateOnCreate}
                    <ToggleSwitch checked={activateNewPlayer} label={t.player.activateOnCreate} onChange={setActivateNewPlayer}/>
                  </div>
                  <p className="dialog-hint">{t.player.scoresUntouchedNote}</p>
                  <div className="dialog-actions">
                    <button className="desk-button fluent-btn-primary" disabled={busy || running || !trimmedNewId || Boolean(issue)}>
                      {playerBusy ? t.player.creating : t.player.createAction}
                    </button>
                    <button type="button" className="desk-button fluent-btn-secondary" onClick={() => setShowNewPlayerForm(false)}>{c.cancel}</button>
                  </div>
                </form>
              )}
            </>
          )}
          {panel === "preset" && (
            <>
              <div className="choice-list">
                {instance.presets.length === 0 && <p className="dialog-hint">{c.noPreset}</p>}
                {instance.presets.map(p => (
                  <div className="preset-entry" key={p.id}>
                    <button type="button" aria-pressed={p.id === instance.activePresetId} className="desk-choice"
                      onClick={async () => { if (await applyPreset(p)) close(); }}>
                      <Bookmark/>
                      <span className="choice-main"><strong>{p.name}</strong><code>{p.coreJar}</code>
                        <small>Mod {p.enabledModIds.length} · IR {p.enabledIrPaths.length} · {p.jvmMaxMemMb} MB</small></span>
                      {p.id === instance.activePresetId && <Check aria-label={c.selected}/>}
                    </button>
                    {pendingDelete === p.id ? (
                      <div className="preset-confirm">
                        <button type="button" className="dialog-remove" onClick={() => { void deletePreset(p.id); setPendingDelete(null); }}>{c.del}</button>
                        <button type="button" className="desk-icon" onClick={() => setPendingDelete(null)} aria-label={c.cancel}><X/></button>
                      </div>
                    ) : (
                      <button type="button" className="desk-icon" title={c.del} aria-label={c.del + " " + p.name}
                        onClick={() => setPendingDelete(p.id)}><Trash2/></button>
                    )}
                  </div>
                ))}
              </div>
              <form className="dialog-actions" onSubmit={e => {e.preventDefault(); void savePreset();}}>
                <input className="fluent-input" value={presetName} placeholder={t.play.presetNamePlaceholder}
                  aria-label={t.play.presetNamePlaceholder} onChange={e => setPresetName(e.target.value)}/>
                <button className="desk-button fluent-btn-primary" disabled={!presetName.trim() || !available}
                  title={t.play.saveCurrentPreset}><Plus/>{c.create}</button>
              </form>
              {Boolean(scan?.batFiles.length) && <button type="button" className="dialog-link" onClick={() => setPanel("bat")}>
                <FileCode2 size={15}/>{t.play.importBat}</button>}
            </>
          )}
          {panel === "bat" && (
            <>
              <p className="dialog-hint">{t.play.importBatDesc}</p>
              <div className="choice-list">
                {scan?.batFiles.map(bat => (
                  <button type="button" key={bat.fileName} className="desk-choice" onClick={() => importBat(bat)}>
                    <FileCode2/>
                    <span className="choice-main">
                      <strong>{bat.fileName}</strong>
                      <code>{[bat.coreJar, ...bat.agentJars, bat.maxMemMb && bat.maxMemMb + " MB"].filter(Boolean).join(" · ")}</code>
                      <small>{t.play.applyBat}</small>
                    </span><ChevronRight/>
                  </button>
                ))}
              </div>
            </>
          )}
          {panel === "addons" && (
            <>
              <div className="panel-title"><h3>{t.nav.mods}</h3>
                <button type="button" onClick={() => onNavigate("mods")}>{t.play.manageMods}<ArrowUpRight/></button>
              </div>
              <div className="choice-list">
                {!instance.mods.length && <p className="dialog-hint">{t.play.noModsFound}</p>}
                {instance.mods.map(m => (
                  <div className="desk-choice" key={m.id}>
                    <Puzzle/><span className="choice-main"><strong>{m.name} <small>{m.version}</small></strong>
                      <code>{m.jarPath}</code></span>
                    <ToggleSwitch checked={m.enabled} onChange={() => toggleMod(m.id)} label={m.name}/>
                  </div>
                ))}
              </div>
              <div className="panel-title"><h3>{t.nav.ir}</h3>
                <button type="button" onClick={() => onNavigate("ir")}>{t.play.manageIr}<ArrowUpRight/></button>
              </div>
              <div className="choice-list">
                {!scan?.irPlugins.length && <p className="dialog-hint">{t.play.noIrFound}</p>}
                {scan?.irPlugins.map(ir => (
                  <div className="desk-choice" key={ir.relPath}>
                    <Globe/><span className="choice-main"><strong>{ir.irName}
                      {ir.isRenamedDisabled && <Badge tone="warn">.jarr</Badge>}</strong><code>{ir.relPath}</code></span>
                    <ToggleSwitch checked={instance.enabledIrPaths.includes(ir.relPath)} onChange={() => toggleIr(ir.relPath)} label={ir.irName}/>
                  </div>
                ))}
              </div>
            </>
          )}
          {panel === "chart" && (
            <>
              <label className="chart-path">{t.play.quickBmsDesc}
                <input className="fluent-input" value={bmsPath} placeholder={c.path} onChange={e => setBmsPath(e.target.value)}/>
              </label>
              <button type="button" className="dialog-link" onClick={pickBmsFile}><FolderOpen size={16}/>{t.play.pickBms}</button>
              <div className="dialog-actions">
                {(["bms","autoplay","practice"] as const).map(mode => (
                  <button key={mode} className={"desk-button " + (mode === "bms" ? "fluent-btn-primary" : "fluent-btn-secondary")}
                    disabled={busy || running || scanning || !available || !bmsPath.trim()} onClick={() => run(mode, bmsPath.trim())}>
                    {mode === "bms" ? c.play : mode === "autoplay" ? c.auto : c.practice}
                  </button>
                ))}
              </div>
            </>
          )}
          {panel === "command" && (
            <>
              <pre className="command-preview select-text" role={previewError ? "alert" : undefined}>{cmdPreview || c.loadingCommand}</pre>
              <button type="button" className="desk-button fluent-btn-secondary" disabled={!cmdPreview || previewError} onClick={copyCommand}>
                {copiedCmd ? <Check/> : <Copy/>}{copiedCmd ? c.saved : t.play.copyCmd}
              </button>
            </>
          )}
        </LauncherDialog>
      )}
    </div>
  );
};
