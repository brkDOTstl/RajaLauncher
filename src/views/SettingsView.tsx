import React, { useEffect, useRef, useState } from "react";
import {
  Monitor,
  Volume2,
  User,
  Sparkles,
  Save,
  RefreshCw,
  RotateCcw,
  ShieldCheck,
  AlertTriangle,
  Database,
  Check,
  Pencil,
  UserPlus,
  Plus,
  Play,
  Folder,
} from "lucide-react";
import { api } from "../api";
import { useCoreCapabilities } from "../hooks/useCoreCapabilities";
import {
  Badge,
  PageHeader,
  SectionTitle,
  SettingsRow,
  SignedIntInput,
  ToggleSwitch,
} from "../components/ui";
import { RESOLUTION_PRESETS } from "../data/presets";
import type { Translations } from "../i18n";
import type { GameInstance, GameScanResult } from "../types";

interface Props {
  t: Translations;
  instance: GameInstance;
  scan: GameScanResult | null;
  gameRunning?: boolean;
  subTab?: SubTab;
  onSubTabChange?: (tab: SubTab) => void;
  launchPlayerId: string;
  activePlayerId: string;
  playerReloadKey?: number;
  onSelectPlayer: (id: string) => void;
  onSwitchLaunchPlayer: (id: string) => Promise<void>;
  onCreatePlayerProfile: (
    playerId: string,
    displayName: string | null,
    activate: boolean
  ) => Promise<void>;
  onRenamePlayerDisplayName: (playerId: string, displayName: string) => Promise<void>;
  onSysConfigUpdated: () => Promise<void>;
  notify: (msg: string, isError?: boolean) => void;
}

type SubTab = "display" | "audio" | "player" | "extra";

const MAX_PLAYER_UTF16_LEN = 64;

function formatScoreDbSize(bytes: number): string {
  if (bytes >= 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  if (bytes >= 1024) return `${Math.round(bytes / 1024)} KB`;
  return `${bytes} B`;
}

function deriveLegacyLr2Mode(raw: Record<string, any>): boolean {
  const primary = raw.primaryScoringRuleIds;
  if (!primary || typeof primary !== "object" || Array.isArray(primary)) {
    return false;
  }
  const beat7k = primary["BEAT_7K"];
  if (beat7k === "beatoraja" || beat7k === "lr2") {
    return beat7k === "lr2";
  }
  return Object.values(primary).some((v) => v === "lr2");
}

function deriveLegacySyncScoring(
  raw: Record<string, any>,
  explicitLr2: boolean | null
): boolean {
  if (explicitLr2 === null && deriveLegacyLr2Mode(raw)) {
    return true;
  }
  return (
    Array.isArray(raw.secondaryScoringRuleIds) &&
    raw.secondaryScoringRuleIds.includes("lr2")
  );
}

export function resolvePlayerScoringSwitches(raw: Record<string, any>): {
  lr2Mode: boolean;
  syncScoring: boolean;
  hasExplicit: boolean;
} {
  const explicitLr2 = typeof raw.lr2Mode === "boolean" ? raw.lr2Mode : null;
  const explicitSync =
    typeof raw.syncScoring === "boolean" ? raw.syncScoring : null;
  return {
    lr2Mode: explicitLr2 !== null ? explicitLr2 : deriveLegacyLr2Mode(raw),
    syncScoring:
      explicitSync !== null
        ? explicitSync
        : deriveLegacySyncScoring(raw, explicitLr2),
    hasExplicit: explicitLr2 !== null || explicitSync !== null,
  };
}

export const SettingsView: React.FC<Props> = ({
  t,
  instance,
  scan,
  gameRunning = false,
  subTab: propSubTab,
  onSubTabChange,
  launchPlayerId,
  activePlayerId,
  playerReloadKey = 0,
  onSelectPlayer,
  onSwitchLaunchPlayer,
  onCreatePlayerProfile,
  onRenamePlayerDisplayName,
  onSysConfigUpdated,
  notify,
}) => {
  const [internalSubTab, setInternalSubTab] = useState<SubTab>("display");
  const subTab = propSubTab ?? internalSubTab;
  const setSubTab = onSubTabChange ?? setInternalSubTab;
  const [sysRaw, setSysRaw] = useState<Record<string, any>>({});
  const [hasEd, setHasEd] = useState(false);
  const [playerRaw, setPlayerRaw] = useState<Record<string, any>>({});
  const [playerLoadState, setPlayerLoadState] = useState<
    "idle" | "loading" | "ready" | "error"
  >("idle");
  const [playerLoadedKey, setPlayerLoadedKey] = useState<string>("");
  const [playerLoadError, setPlayerLoadError] = useState<string | null>(null);
  const [scoringSwitchesDirty, setScoringSwitchesDirty] = useState(false);
  const [audioDevices, setAudioDevices] = useState<string[]>([]);
  const [saving, setSaving] = useState(false);
  const [profileBusy, setProfileBusy] = useState(false);
  const [displayNameDraft, setDisplayNameDraft] = useState("");
  const [showCreateForm, setShowCreateForm] = useState(false);
  const [newPlayerId, setNewPlayerId] = useState("");
  const [newDisplayName, setNewDisplayName] = useState("");
  const [activateOnCreate, setActivateOnCreate] = useState(false);

  const currentPlayerKey = activePlayerId
    ? `${instance.gameDir.toLowerCase()}|${activePlayerId.toLowerCase()}`
    : "";
  const { capabilities: caps } = useCoreCapabilities(
    instance.gameDir,
    instance.selectedCoreJar,
    scan
  );
  const hasEdCap =
    caps.skipDecideScreen ||
    caps.enableHttp ||
    caps.downloadSource ||
    caps.defaultDownloadUrl ||
    caps.downloadDirectory;
  const hasAnyExtraCap = hasEdCap || caps.obsWs;

  useEffect(() => {
    if (subTab === "extra" && !hasAnyExtraCap) {
      setSubTab("display");
    }
  }, [subTab, hasAnyExtraCap, setSubTab]);
  const playerLoadSeqRef = useRef(0);
  const currentPlayerKeyRef = useRef(currentPlayerKey);
  currentPlayerKeyRef.current = currentPlayerKey;
  const currentGameDirRef = useRef(instance.gameDir);
  currentGameDirRef.current = instance.gameDir;
  const playerReady = Boolean(
    activePlayerId &&
      playerLoadState === "ready" &&
      playerLoadedKey === currentPlayerKey
  );

  const loadAll = async () => {
    const targetGameDir = instance.gameDir;
    try {
      const sys = await api.readSysConfig(targetGameDir);
      if (currentGameDirRef.current !== targetGameDir) return;
      setSysRaw(sys.raw || {});
      setHasEd(sys.hasEndlessDreamFields);
      const devs = await api.listAudioDevices();
      if (currentGameDirRef.current !== targetGameDir) return;
      setAudioDevices(devs);
    } catch (e) {
      notify(String(e), true);
    }
  };

  useEffect(() => {
    loadAll();
  }, [instance.gameDir, launchPlayerId, playerReloadKey]);

  useEffect(() => {
    const seq = ++playerLoadSeqRef.current;
    currentPlayerKeyRef.current = currentPlayerKey;
    setScoringSwitchesDirty(false);
    setPlayerRaw({});
    setDisplayNameDraft("");
    setPlayerLoadedKey("");
    setPlayerLoadError(null);
    if (!activePlayerId) {
      setPlayerLoadState("idle");
      return;
    }
    setPlayerLoadState("loading");
    let cancelled = false;
    api
      .readPlayerConfig(instance.gameDir, activePlayerId)
      .then((res) => {
        if (
          cancelled ||
          seq !== playerLoadSeqRef.current ||
          currentPlayerKeyRef.current !== currentPlayerKey
        ) {
          return;
        }
        setPlayerRaw(res.raw || {});
        setDisplayNameDraft(String(res.raw?.name ?? activePlayerId));
        setPlayerLoadedKey(currentPlayerKey);
        setPlayerLoadState("ready");
        setPlayerLoadError(null);
      })
      .catch((e) => {
        if (cancelled || seq !== playerLoadSeqRef.current) return;
        setPlayerRaw({});
        setPlayerLoadedKey("");
        setPlayerLoadState("error");
        setPlayerLoadError(String(e));
        notify(String(e), true);
      });
    return () => {
      cancelled = true;
    };
  }, [instance.gameDir, activePlayerId, playerReloadKey]);

  const setSysField = (key: string, val: any) => {
    setSysRaw((prev) => ({ ...prev, [key]: val }));
  };

  const setAudioField = (key: string, val: any) => {
    setSysRaw((prev) => ({
      ...prev,
      audio: { ...(prev.audio || {}), [key]: val },
    }));
  };

  const setPlayerField = (key: string, val: any) => {
    if (!playerReady) return;
    setPlayerRaw((prev) => ({ ...prev, [key]: val }));
  };

  const handleToggleLr2Mode = (v: boolean) => {
    if (!playerReady || !caps.lr2Mode) return;
    setPlayerRaw((prev) => {
      const prevResolved = resolvePlayerScoringSwitches(prev);
      return {
        ...prev,
        lr2Mode: v,
        ...(caps.syncScoring
          ? {
              syncScoring:
                typeof prev.syncScoring === "boolean"
                  ? prev.syncScoring
                  : prevResolved.syncScoring,
            }
          : {}),
      };
    });
    setScoringSwitchesDirty(true);
  };

  const handleToggleSyncScoring = (v: boolean) => {
    if (!playerReady || !caps.syncScoring) return;
    setPlayerRaw((prev) => {
      const prevResolved = resolvePlayerScoringSwitches(prev);
      return {
        ...prev,
        ...(caps.lr2Mode
          ? {
              lr2Mode:
                typeof prev.lr2Mode === "boolean"
                  ? prev.lr2Mode
                  : prevResolved.lr2Mode,
            }
          : {}),
        syncScoring: v,
      };
    });
    setScoringSwitchesDirty(true);
  };

  const refreshDevices = async () => {
    const devs = await api.listAudioDevices();
    setAudioDevices(devs);
  };

  const handleSave = async () => {
    const saveGameDir = instance.gameDir;
    const savePlayerId = activePlayerId;
    const savePlayerKey = currentPlayerKey;
    const saveLoadSeq = playerLoadSeqRef.current;
    const shouldSavePlayer =
      playerReady && Boolean(savePlayerId) && Object.keys(playerRaw).length > 0;
    const savePlayerSnapshot = playerRaw;
    const saveScoringDirty = scoringSwitchesDirty;

    setSaving(true);
    try {
      const audio = sysRaw.audio || {};
      const sysPatch: Record<string, any> = {
        displaymode: sysRaw.displaymode ?? "WINDOW",
        resolution: sysRaw.resolution ?? "FULLHD",
        useResolution: Boolean(sysRaw.useResolution ?? true),
        windowWidth: Number(sysRaw.windowWidth ?? 1920),
        windowHeight: Number(sysRaw.windowHeight ?? 1080),
        vsync: Boolean(sysRaw.vsync ?? false),
        maxFramePerSecond: Number(sysRaw.maxFramePerSecond ?? 0),
        bga: Number(sysRaw.bga ?? 0),
        bgaExpand: Number(sysRaw.bgaExpand ?? 1),
        folderlamp: Boolean(sysRaw.folderlamp ?? true),
        ...(caps.discordRpc
          ? { useDiscordRPC: Boolean(sysRaw.useDiscordRPC ?? false) }
          : {}),
        ...(caps.clipboardScreenshot
          ? { setClipboardScreenshot: Boolean(sysRaw.setClipboardScreenshot ?? false) }
          : {}),
        audio: {
          driver: audio.driver ?? "PortAudio",
          driverName: audio.driverName ?? "",
          deviceBufferSize: Number(audio.deviceBufferSize ?? 384),
          sampleRate: Number(audio.sampleRate ?? 48000),
          deviceSimultaneousSources: Number(audio.deviceSimultaneousSources ?? 128),
          systemvolume: Number(audio.systemvolume ?? 0.5),
          keyvolume: Number(audio.keyvolume ?? 0.5),
          bgvolume: Number(audio.bgvolume ?? 0.5),
          ...(caps.normalizeVolume && audio.normalizeVolume !== undefined
            ? { normalizeVolume: Boolean(audio.normalizeVolume) }
            : {}),
        },
      };

      const extraFieldCaps: Array<[string, boolean]> = [
        ["skipDecideScreen", caps.skipDecideScreen],
        ["enableHttp", caps.enableHttp],
        ["downloadSource", caps.downloadSource],
        ["defaultDownloadURL", caps.defaultDownloadUrl],
        ["downloadDirectory", caps.downloadDirectory],
        ["useObsWs", caps.obsWs],
        ["obsWsHost", caps.obsWs],
        ["obsWsPort", caps.obsWs],
      ];
      for (const [k, supported] of extraFieldCaps) {
        if (supported && sysRaw[k] !== undefined) {
          sysPatch[k] = sysRaw[k];
        }
      }

      const updatedSys = await api.saveSysConfig(saveGameDir, sysPatch);
      if (currentGameDirRef.current === saveGameDir) {
        setSysRaw(updatedSys.raw);
        setHasEd(updatedSys.hasEndlessDreamFields);
      }

      if (shouldSavePlayer) {
        const resolvedScoring = resolvePlayerScoringSwitches(savePlayerSnapshot);
        const playerPatch: Record<string, any> = {
          name: savePlayerSnapshot.name ?? savePlayerId,
          judgetiming: Number(savePlayerSnapshot.judgetiming ?? 0),
          notesDisplayTimingAutoAdjust: Boolean(
            savePlayerSnapshot.notesDisplayTimingAutoAdjust ?? false
          ),
          lnmode: Number(savePlayerSnapshot.lnmode ?? 0),
          ...(caps.drawLongNoteEnd
            ? {
                drawLongNoteEnd: Boolean(
                  savePlayerSnapshot.drawLongNoteEnd ?? true
                ),
              }
            : {}),
          gaugeAutoShift: Number(savePlayerSnapshot.gaugeAutoShift ?? 0),
          misslayerDuration: Number(savePlayerSnapshot.misslayerDuration ?? 500),
          exitPressDuration: Number(savePlayerSnapshot.exitPressDuration ?? 1000),
          ...(caps.lr2Mode &&
          (saveScoringDirty ||
            typeof savePlayerSnapshot.lr2Mode === "boolean")
            ? { lr2Mode: resolvedScoring.lr2Mode }
            : {}),
          ...(caps.syncScoring &&
          (saveScoringDirty ||
            typeof savePlayerSnapshot.syncScoring === "boolean")
            ? { syncScoring: resolvedScoring.syncScoring }
            : {}),
        };
        const updatedPlayer = await api.savePlayerConfig(
          saveGameDir,
          savePlayerId,
          playerPatch
        );
        if (
          saveLoadSeq === playerLoadSeqRef.current &&
          currentPlayerKeyRef.current === savePlayerKey
        ) {
          setPlayerRaw(updatedPlayer.raw);
          setScoringSwitchesDirty(false);
        }
      }

      if (currentGameDirRef.current === saveGameDir) {
        await onSysConfigUpdated();
      }
      notify(t.app.saved);
    } catch (e) {
      notify(String(e), true);
    } finally {
      setSaving(false);
    }
  };

  const handleRestoreBak = async () => {
    const restoreGameDir = instance.gameDir;
    try {
      const count = await api.restoreSysConfigBak(restoreGameDir);
      if (currentGameDirRef.current === restoreGameDir) {
        await loadAll();
        await onSysConfigUpdated();
      }
      notify(`${t.settings.restoredMsg}${count}`);
    } catch (e) {
      notify(String(e), true);
    }
  };

  const audio = sysRaw.audio || {};
  const currentDevice = String(audio.driverName || "");
  const deviceOptions =
    currentDevice && !audioDevices.includes(currentDevice)
      ? [currentDevice, ...audioDevices]
      : audioDevices;

  const players = scan?.players || [];
  const launchProfile = players.find((p) => p.id === launchPlayerId) || null;
  const editingProfile = players.find((p) => p.id === activePlayerId) || null;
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
  const trimmedDisplayName = displayNameDraft.trim();
  const displayNameTooLong = trimmedDisplayName.length > MAX_PLAYER_UTF16_LEN;
  const profileActionDisabled = Boolean(profileBusy || gameRunning);
  const playerControlsDisabled = !playerReady || saving || gameRunning;
  const resolvedScoring = resolvePlayerScoringSwitches(playerRaw);
  const scoringControlsDisabled = playerControlsDisabled;

  const handleSwitchLaunch = async (playerId: string) => {
    if (!playerId || playerId === launchPlayerId || gameRunning) return;
    setProfileBusy(true);
    try {
      await onSwitchLaunchPlayer(playerId);
    } catch {
      // notified by parent
    } finally {
      setProfileBusy(false);
    }
  };

  const handleSaveDisplayName = async () => {
    if (!activePlayerId || !playerReady || saving || gameRunning) return;
    if (!trimmedDisplayName) {
      notify(t.player.errEmptyDisplayName, true);
      return;
    }
    if (displayNameTooLong) {
      notify(t.player.errDisplayNameTooLong, true);
      return;
    }
    const targetPlayerKey = currentPlayerKey;
    setProfileBusy(true);
    try {
      await onRenamePlayerDisplayName(activePlayerId, trimmedDisplayName);
      if (currentPlayerKeyRef.current === targetPlayerKey) {
        setPlayerField("name", trimmedDisplayName);
      }
    } catch {
      // notified by parent
    } finally {
      setProfileBusy(false);
    }
  };

  const handleCreateProfile = async () => {
    if (gameRunning) return;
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
    setProfileBusy(true);
    try {
      await onCreatePlayerProfile(
        trimmedNewId,
        newDisplayName.trim() || null,
        activateOnCreate
      );
      setNewPlayerId("");
      setNewDisplayName("");
      setShowCreateForm(false);
    } catch {
      // notified by parent
    } finally {
      setProfileBusy(false);
    }
  };

  return (
    <div className="h-full overflow-y-auto">
      <div className="max-w-[920px] mx-auto px-6 py-5 space-y-5">
        <PageHeader
          title={t.settings.title}
          subtitle={t.settings.subtitle}
          actions={
            <>
              {!hasEdCap && scan?.hasConfigBackup && (
                <button
                  onClick={handleRestoreBak}
                  className="fluent-btn-secondary h-9 px-3 rounded-[7px] text-[12px] font-medium flex items-center gap-1.5"
                >
                  <RotateCcw className="w-3.5 h-3.5" />
                  {t.settings.restoreBak}
                </button>
              )}
              <button
                onClick={handleSave}
                disabled={
                  saving ||
                  (subTab === "player" && Boolean(activePlayerId) && !playerReady)
                }
                className="fluent-btn-primary h-9 px-4 rounded-[7px] text-[13px] font-medium flex items-center gap-1.5 disabled:opacity-40"
              >
                <Save className="w-4 h-4" />
                {t.settings.saveChanges}
              </button>
            </>
          }
        />

        {/* InfoBar: Endless Dream status */}
        {hasEdCap && (
          <div
            className={`rounded-[8px] border px-3.5 py-2.5 flex flex-wrap items-center justify-between gap-3 text-[12px] ${
              hasEd
                ? "bg-[var(--accent-soft)] border-[var(--accent-border)] text-[var(--accent-text)]"
                : "bg-[var(--warn-bg)] border-[var(--warn-border)] text-[var(--warn-text)]"
            }`}
          >
            <div className="flex items-center gap-2 font-medium">
              {hasEd ? (
                <ShieldCheck className="w-4 h-4 shrink-0" />
              ) : (
                <AlertTriangle className="w-4 h-4 shrink-0" />
              )}
              <span>{hasEd ? t.settings.edDetected : t.settings.edMissing}</span>
            </div>
            {scan?.hasConfigBackup && (
              <button
                onClick={handleRestoreBak}
                className="fluent-btn-secondary h-7 px-2.5 rounded-[6px] text-[12px] font-medium flex items-center gap-1.5"
              >
                <RotateCcw className="w-3.5 h-3.5" />
                {t.settings.restoreBak}
              </button>
            )}
          </div>
        )}

        {/* Segmented Control Tabs */}
        <div className="inline-flex p-1 rounded-[9px] bg-[var(--bg-sidebar)] border border-[var(--border-subtle)] gap-0.5">
          {(
            [
              ["display", t.settings.tabDisplay, Monitor],
              ["audio", t.settings.tabAudio, Volume2],
              ["player", t.settings.tabPlayer, User],
              ...(hasAnyExtraCap
                ? ([["extra", t.settings.tabExtra, Sparkles]] as const)
                : []),
            ] as const
          ).map(([id, label, Icon]) => {
            const active = subTab === id;
            return (
              <button
                key={id}
                onClick={() => setSubTab(id)}
                className={`px-3.5 py-1.5 rounded-[7px] text-[12px] font-medium flex items-center gap-1.5 transition ${
                  active
                    ? "bg-[var(--bg-surface)] text-[var(--text-primary)] shadow-[var(--shadow-nav-active)]"
                    : "text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                }`}
              >
                <Icon
                  className={`w-3.5 h-3.5 ${
                    active ? "text-[var(--accent)]" : "text-[var(--text-tertiary)]"
                  }`}
                />
                {label}
              </button>
            );
          })}
        </div>

        {/* Display Tab — authentic WinUI 3 SettingsCard stack */}
        {subTab === "display" && (
          <div className="space-y-2">
            <SettingsRow
              title={t.settings.displayMode}
              control={
                <select
                  value={sysRaw.displaymode ?? "WINDOW"}
                  onChange={(e) => setSysField("displaymode", e.target.value)}
                  className="fluent-input h-8 px-2.5 text-[12px] w-52"
                >
                  <option value="WINDOW">{t.settings.modeWindow}</option>
                  <option value="BORDERLESS">{t.settings.modeBorderless}</option>
                  <option value="FULLSCREEN">{t.settings.modeFullscreen}</option>
                </select>
              }
            />
            <SettingsRow
              title={t.settings.resolutionPreset}
              description={t.settings.useResolution}
              control={
                <div className="flex items-center gap-3">
                  <ToggleSwitch
                    checked={Boolean(sysRaw.useResolution ?? true)}
                    onChange={(v) => setSysField("useResolution", v)}
                  />
                  <select
                    value={sysRaw.resolution ?? "FULLHD"}
                    onChange={(e) => setSysField("resolution", e.target.value)}
                    className="fluent-input h-8 px-2.5 text-[12px] w-36"
                  >
                    {RESOLUTION_PRESETS.map((r) => (
                      <option key={r} value={r}>
                        {r}
                      </option>
                    ))}
                  </select>
                </div>
              }
            />
            <SettingsRow
              title={`${t.settings.windowWidth} × ${t.settings.windowHeight}`}
              control={
                <div className="flex items-center gap-2">
                  <input
                    type="number"
                    value={sysRaw.windowWidth ?? 1920}
                    onChange={(e) =>
                      setSysField("windowWidth", Number(e.target.value))
                    }
                    className="fluent-input h-8 px-2.5 text-[12px] w-24 tabular-nums"
                  />
                  <span className="text-[var(--text-tertiary)] text-xs">×</span>
                  <input
                    type="number"
                    value={sysRaw.windowHeight ?? 1080}
                    onChange={(e) =>
                      setSysField("windowHeight", Number(e.target.value))
                    }
                    className="fluent-input h-8 px-2.5 text-[12px] w-24 tabular-nums"
                  />
                </div>
              }
            />
            <SettingsRow
              title={t.settings.maxFps}
              control={
                <input
                  type="number"
                  min={0}
                  value={sysRaw.maxFramePerSecond ?? 0}
                  onChange={(e) =>
                    setSysField("maxFramePerSecond", Number(e.target.value))
                  }
                  className="fluent-input h-8 px-2.5 text-[12px] w-28 tabular-nums"
                />
              }
            />
            <SettingsRow
              title={t.settings.bgaMode}
              control={
                <select
                  value={sysRaw.bga ?? 0}
                  onChange={(e) => setSysField("bga", Number(e.target.value))}
                  className="fluent-input h-8 px-2.5 text-[12px] w-48"
                >
                  <option value={0}>{t.settings.bgaOn}</option>
                  <option value={1}>{t.settings.bgaAuto}</option>
                  <option value={2}>{t.settings.bgaOff}</option>
                </select>
              }
            />
            <SettingsRow
              title={t.settings.bgaExpand}
              control={
                <select
                  value={sysRaw.bgaExpand ?? 1}
                  onChange={(e) => setSysField("bgaExpand", Number(e.target.value))}
                  className="fluent-input h-8 px-2.5 text-[12px] w-72"
                >
                  <option value={0}>{t.settings.bgaExpandFull}</option>
                  <option value={1}>{t.settings.bgaExpandAspect}</option>
                  <option value={2}>{t.settings.bgaExpandOff}</option>
                </select>
              }
            />
            <SettingsRow
              title={t.settings.vsync}
              control={
                <ToggleSwitch
                  checked={Boolean(sysRaw.vsync)}
                  onChange={(v) => setSysField("vsync", v)}
                />
              }
            />
            <SettingsRow
              title={t.settings.folderLamp}
              control={
                <ToggleSwitch
                  checked={Boolean(sysRaw.folderlamp ?? true)}
                  onChange={(v) => setSysField("folderlamp", v)}
                />
              }
            />
            {caps.discordRpc && (
              <SettingsRow
                title={t.settings.discordRpc}
                control={
                  <ToggleSwitch
                    checked={Boolean(sysRaw.useDiscordRPC)}
                    onChange={(v) => setSysField("useDiscordRPC", v)}
                  />
                }
              />
            )}
            {caps.clipboardScreenshot && (
              <SettingsRow
                title={t.settings.clipboardShot}
                control={
                  <ToggleSwitch
                    checked={Boolean(sysRaw.setClipboardScreenshot)}
                    onChange={(v) => setSysField("setClipboardScreenshot", v)}
                  />
                }
              />
            )}
          </div>
        )}

        {/* Audio Tab */}
        {subTab === "audio" && (
          <div className="space-y-2">
            <SettingsRow
              title={t.settings.audioDriver}
              control={
                <select
                  value={audio.driver ?? "PortAudio"}
                  onChange={(e) => setAudioField("driver", e.target.value)}
                  className="fluent-input h-8 px-2.5 text-[12px] w-80"
                >
                  <option value="PortAudio">PortAudio (WASAPI / ASIO / DirectSound)</option>
                  <option value="OpenAL">OpenAL</option>
                  <option value="ASIO">ASIO</option>
                  <option value="Audalay">Audalay / Direct</option>
                </select>
              }
            />
            <SettingsRow
              title={t.settings.audioDevice}
              control={
                <div className="flex items-center gap-1.5">
                  <select
                    value={currentDevice}
                    onChange={(e) => setAudioField("driverName", e.target.value)}
                    className="fluent-input h-8 px-2.5 text-[12px] w-64"
                  >
                    <option value="">Default</option>
                    {deviceOptions.map((d) => (
                      <option key={d} value={d}>
                        {d}
                      </option>
                    ))}
                  </select>
                  <button
                    onClick={refreshDevices}
                    title={t.settings.refreshDevices}
                    className="fluent-btn-secondary w-8 h-8 rounded-[6px] flex items-center justify-center text-[var(--text-secondary)]"
                  >
                    <RefreshCw className="w-3.5 h-3.5" />
                  </button>
                </div>
              }
            />
            <SettingsRow
              title={t.settings.bufferSize}
              control={
                <input
                  type="number"
                  step={32}
                  value={audio.deviceBufferSize ?? 384}
                  onChange={(e) =>
                    setAudioField("deviceBufferSize", Number(e.target.value))
                  }
                  className="fluent-input h-8 px-2.5 text-[12px] w-28 tabular-nums"
                />
              }
            />
            <SettingsRow
              title={t.settings.sampleRate}
              control={
                <select
                  value={audio.sampleRate ?? 48000}
                  onChange={(e) =>
                    setAudioField("sampleRate", Number(e.target.value))
                  }
                  className="fluent-input h-8 px-2.5 text-[12px] w-32 tabular-nums"
                >
                  <option value={44100}>44100 Hz</option>
                  <option value={48000}>48000 Hz</option>
                  <option value={96000}>96000 Hz</option>
                </select>
              }
            />
            <SettingsRow
              title={t.settings.simultaneous}
              control={
                <input
                  type="number"
                  value={audio.deviceSimultaneousSources ?? 128}
                  onChange={(e) =>
                    setAudioField(
                      "deviceSimultaneousSources",
                      Number(e.target.value)
                    )
                  }
                  className="fluent-input h-8 px-2.5 text-[12px] w-28 tabular-nums"
                />
              }
            />
            {caps.normalizeVolume && (
              <SettingsRow
                title={t.settings.normalizeVol}
                control={
                  <ToggleSwitch
                    checked={Boolean(audio.normalizeVolume ?? false)}
                    onChange={(v) => setAudioField("normalizeVolume", v)}
                  />
                }
              />
            )}

            {/* Volume Mixer Card */}
            <div className="surface-card p-4 grid grid-cols-1 md:grid-cols-3 gap-5">
              {(
                [
                  ["systemvolume", t.settings.volSystem],
                  ["keyvolume", t.settings.volKey],
                  ["bgvolume", t.settings.volBg],
                ] as const
              ).map(([k, label]) => {
                const v = Number(audio[k] ?? 0.5);
                return (
                  <div key={k} className="space-y-1.5">
                    <div className="flex justify-between text-[12px]">
                      <span className="font-medium text-[var(--text-secondary)]">
                        {label}
                      </span>
                      <span className="font-mono font-semibold text-[var(--accent-text)] tabular-nums">
                        {Math.round(v * 100)}%
                      </span>
                    </div>
                    <input
                      type="range"
                      min={0}
                      max={1}
                      step={0.01}
                      value={v}
                      onChange={(e) => setAudioField(k, Number(e.target.value))}
                      className="w-full accent-[var(--accent)]"
                    />
                  </div>
                );
              })}
            </div>
          </div>
        )}

        {/* Player Tab */}
        {subTab === "player" && (
          <div className="space-y-4">
            {/* Player Profile Manager Section */}
            <section className="surface-card p-4 space-y-4">
              <div className="flex flex-wrap items-start justify-between gap-3">
                <div>
                  <h2 className="text-[15px] font-semibold text-[var(--text-primary)]">
                    {t.player.profileManagerTitle}
                  </h2>
                  <p className="text-[12px] text-[var(--text-secondary)] mt-0.5">
                    {t.player.profileManagerSubtitle}
                  </p>
                </div>
                <button
                  type="button"
                  onClick={() => setShowCreateForm((v) => !v)}
                  disabled={profileActionDisabled}
                  className="fluent-btn-secondary h-8 px-3 rounded-[7px] text-[12px] font-medium flex items-center gap-1.5 disabled:opacity-40"
                >
                  <UserPlus className="w-3.5 h-3.5 text-[var(--accent)]" />
                  {t.player.newPlayerBtn}
                </button>
              </div>

              {/* Active Launch Player vs Currently Editing Profile */}
              <div className="grid grid-cols-1 md:grid-cols-2 gap-3">
                <div className="rounded-[9px] border border-[var(--accent-border)] bg-[var(--accent-soft)]/35 p-3 space-y-1.5">
                  <div className="flex items-center justify-between gap-2">
                    <span className="text-[11px] font-semibold uppercase tracking-[0.04em] text-[var(--accent-text)]">
                      {t.player.launchPlayerLabel} (config_sys.json)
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
                  </div>
                  <div className="text-[14px] font-semibold text-[var(--text-primary)]">
                    {launchProfile
                      ? `${launchProfile.name} (${launchProfile.id})`
                      : launchPlayerId || "—"}
                  </div>
                  <div className="text-[11px] text-[var(--text-secondary)]">
                    {t.player.launchPlayerHint}
                  </div>
                </div>

                <div
                  className={`rounded-[9px] border p-3 space-y-1.5 ${
                    activePlayerId && activePlayerId !== launchPlayerId
                      ? "border-[var(--warn-border)] bg-[var(--warn-bg)]/50"
                      : "border-[var(--border-subtle)] bg-[var(--bg-surface-subtle)]/70"
                  }`}
                >
                  <div className="flex items-center justify-between gap-2">
                    <span className="text-[11px] font-semibold uppercase tracking-[0.04em] text-[var(--text-secondary)]">
                      {t.player.editingPlayerLabel}
                    </span>
                    {activePlayerId && activePlayerId !== launchPlayerId && (
                      <button
                        type="button"
                        onClick={() => handleSwitchLaunch(activePlayerId)}
                        disabled={profileActionDisabled}
                        className="fluent-btn-primary h-6 px-2.5 rounded-[5px] text-[11px] font-medium flex items-center gap-1 disabled:opacity-40"
                      >
                        <Play className="w-2.5 h-2.5 fill-current" />
                        {t.player.setAsLaunchPlayer}
                      </button>
                    )}
                  </div>
                  <div className="text-[14px] font-semibold text-[var(--text-primary)]">
                    {editingProfile
                      ? `${editingProfile.name} (${editingProfile.id})`
                      : activePlayerId || "—"}
                  </div>
                  <div className="text-[11px] text-[var(--text-secondary)]">
                    {activePlayerId && activePlayerId !== launchPlayerId
                      ? t.player.editingDiffersWarning
                      : t.player.editingPlayerHint}
                  </div>
                </div>
              </div>

              {/* Create New Player Form */}
              {showCreateForm && (
                <div className="rounded-[9px] border border-[var(--border-default)] bg-[var(--bg-surface-subtle)]/75 p-3.5 space-y-3">
                  <div className="text-[13px] font-semibold text-[var(--text-primary)]">
                    {t.player.createPlayerTitle}
                  </div>
                  <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
                    <div className="space-y-1">
                      <label className="block text-[11px] font-medium text-[var(--text-secondary)]">
                        {t.player.playerIdLabel}
                      </label>
                      <input
                        value={newPlayerId}
                        maxLength={MAX_PLAYER_UTF16_LEN}
                        onChange={(e) => setNewPlayerId(e.target.value)}
                        placeholder={t.player.playerIdPlaceholder}
                        className="fluent-input h-8 px-2.5 text-[12px] font-mono w-full"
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
                        onKeyDown={(e) => e.key === "Enter" && handleCreateProfile()}
                        placeholder={t.player.displayNamePlaceholder}
                        className="fluent-input h-8 px-2.5 text-[12px] w-full"
                      />
                    </div>
                  </div>

                  {(newIdDuplicate ||
                    newIdInvalid ||
                    newIdReserved ||
                    newIdTooLong ||
                    newDisplayNameTooLong) && (
                    <div className="rounded-[7px] border border-[var(--danger-border)] bg-[var(--danger-bg)] px-3 py-2 text-[12px] text-[var(--danger-text)] flex items-center gap-2 font-medium">
                      <AlertTriangle className="w-4 h-4 shrink-0" />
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

                  <div className="flex flex-wrap items-center justify-between gap-3">
                    <div className="flex items-center gap-2">
                      <ToggleSwitch
                        checked={activateOnCreate}
                        onChange={setActivateOnCreate}
                        label={t.player.activateOnCreate}
                      />
                      <span className="text-[12px] text-[var(--text-secondary)]">
                        {t.player.activateOnCreate}
                      </span>
                    </div>
                    <div className="flex items-center gap-2">
                      <button
                        type="button"
                        onClick={() => setShowCreateForm(false)}
                        className="fluent-btn-secondary h-8 px-3 rounded-[6px] text-[12px]"
                      >
                        {t.player.cancel}
                      </button>
                      <button
                        type="button"
                        onClick={handleCreateProfile}
                        disabled={
                          profileActionDisabled ||
                          !trimmedNewId ||
                          newIdDuplicate ||
                          newIdInvalid ||
                          newIdReserved ||
                          newIdTooLong ||
                          newDisplayNameTooLong
                        }
                        className="fluent-btn-primary h-8 px-3.5 rounded-[6px] text-[12px] font-medium flex items-center gap-1.5 disabled:opacity-40"
                      >
                        <Plus className="w-3.5 h-3.5" />
                        {profileBusy ? t.player.creating : t.player.createAction}
                      </button>
                    </div>
                  </div>

                  <div className="text-[11px] text-[var(--text-tertiary)]">
                    {t.player.scoresUntouchedNote}
                  </div>
                </div>
              )}

              {/* Profile List */}
              <div className="space-y-1.5">
                <div className="text-[12px] font-medium text-[var(--text-secondary)]">
                  {t.player.profileListTitle} ({players.length})
                </div>
                {players.length === 0 ? (
                  <div className="rounded-[8px] border border-[var(--border-subtle)] p-4 text-[12px] text-[var(--text-tertiary)] text-center">
                    {t.player.noPlayers}
                  </div>
                ) : (
                  <div className="rounded-[8px] border border-[var(--border-subtle)] divide-y divide-[var(--border-subtle)] overflow-hidden">
                    {players.map((p) => {
                      const isLaunch = p.id === launchPlayerId;
                      const isEditing = p.id === activePlayerId;
                      return (
                        <div
                          key={p.id}
                          className={`px-3.5 py-2.5 flex flex-wrap items-center justify-between gap-2.5 transition-colors ${
                            isEditing
                              ? "bg-[var(--accent-soft)]/25"
                              : "hover:bg-[var(--bg-surface-subtle)]/70"
                          }`}
                        >
                          <div className="min-w-0 space-y-0.5">
                            <div className="flex flex-wrap items-center gap-1.5">
                              <span className="text-[13px] font-semibold text-[var(--text-primary)]">
                                {p.name}
                              </span>
                              <span className="text-[11px] font-mono text-[var(--text-tertiary)] flex items-center gap-1">
                                <Folder className="w-3 h-3" />
                                player/{p.id}
                              </span>
                              {isLaunch && (
                                <Badge tone="accent">{t.player.isLaunchPlayerBadge}</Badge>
                              )}
                              {isEditing && (
                                <Badge tone="neutral">{t.player.isEditingBadge}</Badge>
                              )}
                              <Badge tone={p.hasScoreDb ? "success" : "neutral"}>
                                <Database className="w-3 h-3" />
                                {p.hasScoreDb
                                  ? `${t.player.scoreDbPresent} · ${formatScoreDbSize(p.scoreDbSize)}`
                                  : t.player.scoreDbMissing}
                              </Badge>
                            </div>
                          </div>

                          <div className="flex items-center gap-1.5 shrink-0">
                            {!isEditing && (
                              <button
                                type="button"
                                onClick={() => onSelectPlayer(p.id)}
                                className="fluent-btn-secondary h-7 px-2.5 rounded-[6px] text-[12px] font-medium flex items-center gap-1"
                              >
                                <Pencil className="w-3 h-3" />
                                {t.player.editProfileAction}
                              </button>
                            )}
                            {!isLaunch && (
                              <button
                                type="button"
                                onClick={() => handleSwitchLaunch(p.id)}
                                disabled={profileActionDisabled}
                                className="fluent-btn-primary h-7 px-2.5 rounded-[6px] text-[12px] font-medium flex items-center gap-1 disabled:opacity-40"
                              >
                                <Check className="w-3 h-3" />
                                {t.player.setAsLaunchPlayer}
                              </button>
                            )}
                          </div>
                        </div>
                      );
                    })}
                  </div>
                )}
              </div>

              {/* Save Display Name (config_player.json.name only) */}
              {activePlayerId && (
                <div className="pt-3 border-t border-[var(--border-subtle)] space-y-2">
                  <div className="flex flex-wrap items-center justify-between gap-3">
                    <div className="min-w-0">
                      <div className="text-[13px] font-medium text-[var(--text-primary)]">
                        {t.settings.playerDisplayName} ({activePlayerId})
                      </div>
                      <div className="text-[11px] text-[var(--text-tertiary)] mt-0.5">
                        {t.player.folderIdVsDisplayNameNote}
                      </div>
                    </div>
                    <div className="flex items-center gap-2 shrink-0">
                      <input
                        value={displayNameDraft}
                        maxLength={MAX_PLAYER_UTF16_LEN}
                        disabled={playerControlsDisabled || profileBusy}
                        onChange={(e) => setDisplayNameDraft(e.target.value)}
                        onKeyDown={(e) => e.key === "Enter" && handleSaveDisplayName()}
                        className="fluent-input h-8 px-2.5 text-[12px] w-52 disabled:opacity-40"
                      />
                      <button
                        type="button"
                        onClick={handleSaveDisplayName}
                        disabled={
                          profileActionDisabled ||
                          playerControlsDisabled ||
                          !trimmedDisplayName ||
                          displayNameTooLong
                        }
                        className="fluent-btn-primary h-8 px-3 rounded-[6px] text-[12px] font-medium flex items-center gap-1.5 disabled:opacity-40"
                      >
                        <Check className="w-3.5 h-3.5" />
                        {profileBusy ? t.player.saving : t.player.saveDisplayName}
                      </button>
                    </div>
                  </div>
                  {displayNameTooLong && (
                    <div className="rounded-[7px] border border-[var(--danger-border)] bg-[var(--danger-bg)] px-3 py-2 text-[12px] text-[var(--danger-text)] flex items-center gap-2 font-medium">
                      <AlertTriangle className="w-4 h-4 shrink-0" />
                      <span>{t.player.errDisplayNameTooLong}</span>
                    </div>
                  )}
                  <div className="text-[11px] text-[var(--text-tertiary)]">
                    {t.player.scoresUntouchedNote}
                  </div>
                </div>
              )}
            </section>

            {/* Existing Player Settings for activePlayerId */}
            <div className="space-y-2">
              <SectionTitle
                right={
                  activePlayerId ? (
                    <Badge tone="neutral">
                      {t.player.editingPlayerLabel}: {activePlayerId}
                    </Badge>
                  ) : undefined
                }
              >
                {t.player.playerSettingsTitle}
              </SectionTitle>
              {playerLoadState === "loading" && (
                <div className="rounded-[8px] border border-[var(--border-subtle)] bg-[var(--bg-surface-subtle)] px-3.5 py-2.5 text-[12px] text-[var(--text-secondary)] flex items-center gap-2">
                  <RefreshCw className="w-3.5 h-3.5 animate-spin shrink-0 text-[var(--accent)]" />
                  <span>{t.settings.playerConfigLoading}</span>
                </div>
              )}
              {playerLoadState === "error" && (
                <div
                  role="alert"
                  className="rounded-[8px] border border-[var(--danger-border)] bg-[var(--danger-bg)] px-3.5 py-2.5 text-[12px] text-[var(--danger-text)] flex items-center gap-2 font-medium"
                >
                  <AlertTriangle className="w-4 h-4 shrink-0" />
                  <span>
                    {t.settings.playerConfigLoadFailed}
                    {playerLoadError ? `: ${playerLoadError}` : ""}
                  </span>
                </div>
              )}
              <SettingsRow
                title={t.settings.judgeTiming}
                control={
                  <SignedIntInput
                    value={Number(playerRaw.judgetiming ?? 0)}
                    disabled={playerControlsDisabled}
                    onChange={(v) => setPlayerField("judgetiming", v)}
                    className="fluent-input h-8 px-2.5 text-[12px] w-28 font-mono text-right tabular-nums disabled:opacity-40"
                  />
                }
              />
              <SettingsRow
                title={t.settings.autoAdjustTiming}
                control={
                  <ToggleSwitch
                    checked={Boolean(playerRaw.notesDisplayTimingAutoAdjust ?? false)}
                    disabled={playerControlsDisabled}
                    onChange={(v) =>
                      setPlayerField("notesDisplayTimingAutoAdjust", v)
                    }
                  />
                }
              />
              <SettingsRow
                title={t.settings.lnMode}
                control={
                  <select
                    value={playerRaw.lnmode ?? 0}
                    disabled={playerControlsDisabled}
                    onChange={(e) =>
                      setPlayerField("lnmode", Number(e.target.value))
                    }
                    className="fluent-input h-8 px-2.5 text-[12px] w-56 disabled:opacity-40"
                  >
                    <option value={0}>{t.settings.lnMode0}</option>
                    <option value={1}>{t.settings.lnMode1}</option>
                    <option value={2}>{t.settings.lnMode2}</option>
                  </select>
                }
              />
              {caps.drawLongNoteEnd && (
                <SettingsRow
                  title={t.settings.drawLongNoteEnd}
                  control={
                    <ToggleSwitch
                      checked={Boolean(playerRaw.drawLongNoteEnd ?? true)}
                      disabled={playerControlsDisabled}
                      onChange={(v) => setPlayerField("drawLongNoteEnd", v)}
                    />
                  }
                />
              )}
              <SettingsRow
                title={t.settings.gaugeAutoShift}
                control={
                  <select
                    value={playerRaw.gaugeAutoShift ?? 0}
                    disabled={playerControlsDisabled}
                    onChange={(e) =>
                      setPlayerField("gaugeAutoShift", Number(e.target.value))
                    }
                    className="fluent-input h-8 px-2.5 text-[12px] w-56 disabled:opacity-40"
                  >
                    <option value={0}>{t.settings.gaugeShiftNone}</option>
                    <option value={1}>{t.settings.gaugeShiftContinue}</option>
                    <option value={2}>{t.settings.gaugeShiftSurrender}</option>
                    <option value={3}>{t.settings.gaugeShiftBest}</option>
                    <option value={4}>{t.settings.gaugeShiftSelect}</option>
                  </select>
                }
              />
              <SettingsRow
                title={t.settings.missLayerDuration}
                control={
                  <input
                    type="number"
                    value={playerRaw.misslayerDuration ?? 500}
                    disabled={playerControlsDisabled}
                    onChange={(e) =>
                      setPlayerField("misslayerDuration", Number(e.target.value))
                    }
                    className="fluent-input h-8 px-2.5 text-[12px] w-28 tabular-nums disabled:opacity-40"
                  />
                }
              />
              <SettingsRow
                title={t.settings.exitPressDuration}
                control={
                  <input
                    type="number"
                    value={playerRaw.exitPressDuration ?? 1000}
                    disabled={playerControlsDisabled}
                    onChange={(e) =>
                      setPlayerField("exitPressDuration", Number(e.target.value))
                    }
                    className="fluent-input h-8 px-2.5 text-[12px] w-28 tabular-nums disabled:opacity-40"
                  />
                }
              />
            </div>

            {/* Scoring Mode Switches (config_player.json) */}
            {(caps.lr2Mode || caps.syncScoring) && (
              <div className="space-y-2">
                <SectionTitle
                  right={
                    !resolvedScoring.hasExplicit &&
                    ((caps.lr2Mode && resolvedScoring.lr2Mode) ||
                      (caps.syncScoring && resolvedScoring.syncScoring)) ? (
                      <Badge tone="neutral">{t.settings.scoringModeLegacyHint}</Badge>
                    ) : undefined
                  }
                >
                  {t.settings.scoringModeSection}
                </SectionTitle>
                {caps.lr2Mode && (
                  <SettingsRow
                    title={t.settings.lr2ModeTitle}
                    description={t.settings.lr2ModeDesc}
                    control={
                      <ToggleSwitch
                        checked={resolvedScoring.lr2Mode}
                        disabled={scoringControlsDisabled}
                        onChange={handleToggleLr2Mode}
                        label={t.settings.lr2ModeTitle}
                      />
                    }
                  />
                )}
                {caps.syncScoring && (
                  <SettingsRow
                    title={t.settings.syncScoringTitle}
                    description={t.settings.syncScoringDesc}
                    control={
                      <ToggleSwitch
                        checked={resolvedScoring.syncScoring}
                        disabled={scoringControlsDisabled}
                        onChange={handleToggleSyncScoring}
                        label={t.settings.syncScoringTitle}
                      />
                    }
                  />
                )}
              </div>
            )}
          </div>
        )}

        {/* Endless Dream / Extra Tab */}
        {subTab === "extra" && hasAnyExtraCap && (
          <div className="space-y-2">
            {caps.skipDecideScreen && (
              <SettingsRow
                title={t.settings.skipDecide}
                control={
                  <ToggleSwitch
                    checked={Boolean(sysRaw.skipDecideScreen ?? false)}
                    onChange={(v) => setSysField("skipDecideScreen", v)}
                  />
                }
              />
            )}
            {caps.enableHttp && (
              <SettingsRow
                title={t.settings.enableHttp}
                control={
                  <ToggleSwitch
                    checked={Boolean(sysRaw.enableHttp ?? false)}
                    onChange={(v) => setSysField("enableHttp", v)}
                  />
                }
              />
            )}
            {caps.downloadSource && (
              <SettingsRow
                title={t.settings.downloadSource}
                control={
                  <input
                    value={sysRaw.downloadSource ?? ""}
                    onChange={(e) => setSysField("downloadSource", e.target.value)}
                    placeholder="ginger"
                    className="fluent-input h-8 px-2.5 text-[12px] font-mono w-56"
                  />
                }
              />
            )}
            {caps.defaultDownloadUrl && (
              <SettingsRow
                title={t.settings.downloadUrl}
                control={
                  <input
                    value={sysRaw.defaultDownloadURL ?? ""}
                    onChange={(e) =>
                      setSysField("defaultDownloadURL", e.target.value)
                    }
                    placeholder="https://gingerrush.com/download/package/%s"
                    className="fluent-input h-8 px-2.5 text-[12px] font-mono w-80"
                  />
                }
              />
            )}
            {caps.downloadDirectory && (
              <SettingsRow
                title={t.settings.downloadDir}
                control={
                  <input
                    value={sysRaw.downloadDirectory ?? "http_download"}
                    onChange={(e) =>
                      setSysField("downloadDirectory", e.target.value)
                    }
                    className="fluent-input h-8 px-2.5 text-[12px] font-mono w-56"
                  />
                }
              />
            )}
            {caps.obsWs && (
              <>
                <SettingsRow
                  title={t.settings.obsEnable}
                  control={
                    <ToggleSwitch
                      checked={Boolean(sysRaw.useObsWs ?? false)}
                      onChange={(v) => setSysField("useObsWs", v)}
                    />
                  }
                />
                <SettingsRow
                  title={`${t.settings.obsHost} : ${t.settings.obsPort}`}
                  control={
                    <div className="flex items-center gap-2">
                      <input
                        value={sysRaw.obsWsHost ?? "localhost"}
                        onChange={(e) => setSysField("obsWsHost", e.target.value)}
                        className="fluent-input h-8 px-2.5 text-[12px] font-mono w-40"
                      />
                      <input
                        type="number"
                        value={sysRaw.obsWsPort ?? 4455}
                        onChange={(e) =>
                          setSysField("obsWsPort", Number(e.target.value))
                        }
                        className="fluent-input h-8 px-2.5 text-[12px] font-mono w-24 tabular-nums"
                      />
                    </div>
                  }
                />
              </>
            )}
          </div>
        )}
      </div>
    </div>
  );
};
