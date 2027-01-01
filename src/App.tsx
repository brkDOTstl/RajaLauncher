import React, { useCallback, useEffect, useLayoutEffect, useMemo, useState, lazy, Suspense, useRef } from "react";
import { listen } from "@tauri-apps/api/event";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import {
  Activity,
  AlertCircle,
  BarChart3,
  Bell,
  CheckCircle2,
  Cpu,
  Database,
  DownloadCloud,
  Flame,
  FolderKanban,
  FolderPlus,
  Gamepad2,
  Globe,
  Headphones,
  Languages,
  Layers,
  LayoutGrid,
  Moon,
  Music,
  Palette,
  Play,
  Plug,
  Puzzle,
  QrCode,
  Radio,
  RefreshCw,
  Settings,
  Shield,
  Sliders,
  Sparkles,
  Star,
  Sun,
  Terminal,
  Tv,
  Wifi,
  Wrench,
  Zap,
} from "lucide-react";
import { api, isTauriEnv } from "./api";
import { BrandMark } from "./components/ui";
import { TrackArtwork } from "./components/TrackArtwork";
import { version as packageVersion } from "../package.json";
import { LauncherShell, type LauncherLink } from "./components/LauncherShell";
import { launcherCopy } from "./i18n/launcher";
import { DICT, detectLanguageFromLocale } from "./i18n";
import {
  hasEnhancedCoreOrDepsUpdate,
  resolveUpdatesNavAlert,
  type EnhancedApplyResult,
  type UpdaterProgressEvent,
  type GameInstance,
  type GameScanResult,
  type GameStateEvent,
  type Language,
  type LauncherData,
  type LogLineEvent,
  type PlayerProfileSummary,
  type PluginUiDescriptor,
  type StartupUpdateAlert,
} from "./types";
import { PlayView } from "./views/PlayView";
const UpdatesView = lazy(() => import("./views/UpdatesView").then(module => ({ default: module.UpdatesView })));
const ModsView = lazy(() => import("./views/ModsView").then(module => ({ default: module.ModsView })));
const IrView = lazy(() => import("./views/IrView").then(module => ({ default: module.IrView })));
const SkinsView = lazy(() => import("./views/SkinsView").then(module => ({ default: module.SkinsView })));
const SettingsView = lazy(() => import("./views/SettingsView").then(module => ({ default: module.SettingsView })));
const LibraryView = lazy(() => import("./views/LibraryView").then(module => ({ default: module.LibraryView })));
const PluginHostView = lazy(() => import("./views/PluginHostView").then(module => ({ default: module.PluginHostView })));
const RuntimeView = lazy(() => import("./views/RuntimeView").then(module => ({ default: module.RuntimeView })));
const LogsView = lazy(() => import("./views/LogsView").then(module => ({ default: module.LogsView })));

type TabId =
  | "play"
  | "mods"
  | "ir"
  | "skins"
  | "settings"
  | "library"
  | "runtime"
  | "logs"
  | "updates"
  | `plugin:${string}`;
type SettingsSubTab = "display" | "audio" | "player" | "extra";
type UpdatesSection = "game" | "launcher" | "runtime" | "mods";
type ThemeMode = "light" | "dark";

const PLUGIN_ICON_MAP: Record<string, React.ComponentType<{ className?: string }>> = {
  radio: Radio,
  puzzle: Puzzle,
  sparkles: Sparkles,
  music: Music,
  sliders: Sliders,
  globe: Globe,
  terminal: Terminal,
  wrench: Wrench,
  shield: Shield,
  activity: Activity,
  "bar-chart": BarChart3,
  layout: LayoutGrid,
  layers: Layers,
  zap: Zap,
  bell: Bell,
  tv: Tv,
  headphones: Headphones,
  "gamepad-2": Gamepad2,
  folder: FolderKanban,
  settings: Settings,
  star: Star,
  flame: Flame,
  cpu: Cpu,
  database: Database,
  wifi: Wifi,
  "qr-code": QrCode,
  plug: Plug,
};

function renderPluginTabIcon(plugin: PluginUiDescriptor, active: boolean) {
  if (plugin.iconSvg && plugin.iconSvg.trim().startsWith("<svg")) {
    const src = `data:image/svg+xml;charset=utf-8,${encodeURIComponent(plugin.iconSvg.trim())}`;
    return <img src={src} alt="" className="w-4 h-4 shrink-0 object-contain" />;
  }
  const key = (plugin.icon || "").trim().toLowerCase();
  const Icon = PLUGIN_ICON_MAP[key] || Puzzle;
  return (
    <Icon
      className={`w-4 h-4 shrink-0 ${
        active ? "text-[var(--accent)]" : "text-[var(--text-tertiary)]"
      }`}
    />
  );
}

export default function App() {
  const [theme, setTheme] = useState<ThemeMode>(() => {
    const saved = localStorage.getItem("raja_theme");
    return saved === "light" ? "light" : "dark";
  });
  const [data, setData] = useState<LauncherData | null>(null);
  const [sysLocale, setSysLocale] = useState("zh-CN");
  const [tab, setTab] = useState<TabId>("play");
  const [settingsSubTab, setSettingsSubTab] = useState<SettingsSubTab>("display");
  const [updatesSection, setUpdatesSection] = useState<UpdatesSection>("game");
  const [scan, setScan] = useState<GameScanResult | null>(null);
  const [launchPlayerId, setLaunchPlayerId] = useState("");
  const [activePlayerId, setActivePlayerId] = useState("");
  const [playerReloadKey, setPlayerReloadKey] = useState(0);
  const [gameState, setGameState] = useState<GameStateEvent>({
    running: false,
    pid: null,
    coreJar: null,
    mode: null,
    message: null,
  });
  const [logs, setLogs] = useState<LogLineEvent[]>([]);
  const [toast, setToast] = useState<{ msg: string; isError: boolean } | null>(null);
  const [launcherVersion, setLauncherVersion] = useState(packageVersion);
  const [updaterBusy, setUpdaterBusy] = useState(false);
  const [enhancedProgress, setEnhancedProgress] = useState<UpdaterProgressEvent | null>(null);
  const [launcherProgress, setLauncherProgress] = useState<UpdaterProgressEvent | null>(null);
  const [runtimeProgress, setRuntimeProgress] = useState<UpdaterProgressEvent | null>(null);
  const [loadError, setLoadError] = useState("");
  const [loadAttempt, setLoadAttempt] = useState(0);
  const scanVersion = useRef(0);
  const [scanning, setScanning] = useState(false);
  const [pluginUis, setPluginUis] = useState<PluginUiDescriptor[]>([]);
  const [updateAlert, setUpdateAlert] = useState<StartupUpdateAlert>({
    gameUpdate: false,
    launcherUpdate: false,
    runtimeUpdate: false,
  });
  const launcherStartupCheckedRef = useRef(false);
  const bgInstanceStatusCacheRef = useRef(
    new Map<string, { gameUpdate: boolean; runtimeUpdate: boolean }>()
  );
  const bgInstanceAttemptedRef = useRef(new Set<string>());
  const bgKeyRef = useRef("");
  const launcherAlertEpochRef = useRef(0);
  const bgCompEpochRef = useRef<Map<string, number>>(new Map());

  useLayoutEffect(() => {
    const root = document.documentElement;
    if (theme === "dark") {
      root.classList.add("dark");
    } else {
      root.classList.remove("dark");
    }
    localStorage.setItem("raja_theme", theme);
  }, [theme]);

  const notify = useCallback((msg: string, isError = false) => {
    setToast({ msg, isError });
  }, []);

  useEffect(() => {
    if (!toast) return;
    const id = setTimeout(() => setToast(null), 3500);
    return () => clearTimeout(id);
  }, [toast]);

  // Initial load
  useEffect(() => {
    let active = true;
    setLoadError("");
    Promise.all([api.getSystemLocale(), api.getLauncherData(), api.getGameState(),
      isTauriEnv() ? api.getLauncherVersion() : Promise.resolve(packageVersion)])
      .then(([loc, ld, gs, version]) => {
        if (!active) return;
        setSysLocale(loc);
        setScanning(ld.instances.length > 0);
        setData(ld);
        setGameState(gs);
        setLauncherVersion(version);
      })
      .catch((e) => { if (active) setLoadError(String(e)); });
    return () => { active = false; };
  }, [loadAttempt]);

  // Listen to backend live events
  useEffect(() => {
    if (!isTauriEnv()) return;
    const unlistenLog = listen<LogLineEvent>("game-log", (e) => {
      setLogs((prev) => {
        const next = [...prev, e.payload];
        return next.length > 1500 ? next.slice(next.length - 1500) : next;
      });
    });
    const unlistenState = listen<GameStateEvent>("game-state", (e) => {
      setGameState(e.payload);
    });
    const unlistenUpdater = listen<UpdaterProgressEvent>(
      "updater-progress",
      (e) => {
        if (e.payload.scope === "launcher") {
          setLauncherProgress(e.payload);
        } else if (e.payload.scope === "runtime") {
          setRuntimeProgress(e.payload);
        } else {
          setEnhancedProgress(e.payload);
        }
      }
    );
    return () => {
      unlistenUpdater.then(f => f());
      unlistenLog.then((f) => f());
      unlistenState.then((f) => f());
    };
  }, []);

  const effectiveLang: Language = useMemo(() => {
    if (data?.language) return data.language;
    return detectLanguageFromLocale(sysLocale);
  }, [data?.language, sysLocale]);

  const t = DICT[effectiveLang];
  const c = launcherCopy[effectiveLang];

  const activeInstance: GameInstance | null = useMemo(() => {
    if (!data || data.instances.length === 0) return null;
    return (
      data.instances.find((i) => i.id === data.activeInstanceId) || data.instances[0]
    );
  }, [data]);

  const patchUpdateAlert = useCallback(
    (patch: Partial<StartupUpdateAlert>, syncInstanceCache = false) => {
      setUpdateAlert((prev) => {
        const next: StartupUpdateAlert = {
          gameUpdate: patch.gameUpdate ?? prev.gameUpdate,
          launcherUpdate: patch.launcherUpdate ?? prev.launcherUpdate,
          runtimeUpdate: patch.runtimeUpdate ?? prev.runtimeUpdate,
        };
        if (
          next.gameUpdate === prev.gameUpdate &&
          next.launcherUpdate === prev.launcherUpdate &&
          next.runtimeUpdate === prev.runtimeUpdate
        ) {
          return prev;
        }
        return next;
      });
      if (
        syncInstanceCache &&
        bgKeyRef.current &&
        (patch.gameUpdate !== undefined || patch.runtimeUpdate !== undefined)
      ) {
        const prevEntry = bgInstanceStatusCacheRef.current.get(
          bgKeyRef.current
        ) ?? {
          gameUpdate: false,
          runtimeUpdate: false,
        };
        bgInstanceStatusCacheRef.current.set(bgKeyRef.current, {
          gameUpdate: patch.gameUpdate ?? prevEntry.gameUpdate,
          runtimeUpdate: patch.runtimeUpdate ?? prevEntry.runtimeUpdate,
        });
      }
    },
    []
  );

  const bumpCompEpoch = useCallback((key: string, comp: "game" | "runtime") => {
    if (!key) return;
    const compKey = `${key}::${comp}`;
    bgCompEpochRef.current.set(
      compKey,
      (bgCompEpochRef.current.get(compKey) ?? 0) + 1
    );
  }, []);

  const handleExternalUpdateAlertPatch = useCallback(
    (patch: Partial<StartupUpdateAlert>) => {
      if (patch.launcherUpdate !== undefined) {
        launcherAlertEpochRef.current += 1;
      }
      if (patch.gameUpdate !== undefined) {
        bumpCompEpoch(bgKeyRef.current, "game");
      }
      if (patch.runtimeUpdate !== undefined) {
        bumpCompEpoch(bgKeyRef.current, "runtime");
      }
      patchUpdateAlert(patch, true);
    },
    [bumpCompEpoch, patchUpdateAlert]
  );

  const handleRuntimeAlertChange = useCallback(
    (runtimeUpdate: boolean) => {
      bumpCompEpoch(bgKeyRef.current, "runtime");
      patchUpdateAlert({ runtimeUpdate }, true);
    },
    [bumpCompEpoch, patchUpdateAlert]
  );

  const dataLoaded = Boolean(data);

  useEffect(() => {
    if (!isTauriEnv() || !dataLoaded || launcherStartupCheckedRef.current) {
      return;
    }
    launcherStartupCheckedRef.current = true;
    const launcherEpoch = launcherAlertEpochRef.current;
    api
      .checkLauncherUpdate(false)
      .then((res) => {
        if (launcherEpoch !== launcherAlertEpochRef.current) return;
        patchUpdateAlert({ launcherUpdate: Boolean(res.updateAvailable) });
      })
      .catch(() => {
        // silent startup check
      });
  }, [dataLoaded, patchUpdateAlert]);

  useEffect(() => {
    if (!isTauriEnv() || !dataLoaded) return;
    const gameDir = activeInstance?.gameDir ?? null;
    const selectedCoreJar = activeInstance?.selectedCoreJar ?? null;
    const bgKey = activeInstance
      ? `${activeInstance.gameDir.toLowerCase()}|${(activeInstance.selectedCoreJar ?? "").toLowerCase()}`
      : "__portable__";
    bgKeyRef.current = bgKey;

    const cached = bgInstanceStatusCacheRef.current.get(bgKey);
    patchUpdateAlert(cached ?? { gameUpdate: false, runtimeUpdate: false });

    if (bgInstanceAttemptedRef.current.has(bgKey)) {
      return;
    }

    bgInstanceAttemptedRef.current.add(bgKey);

    const rtCompKey = `${bgKey}::runtime`;
    const rtEpoch = bgCompEpochRef.current.get(rtCompKey) ?? 0;
    api
      .checkBundledRuntimeStatus(gameDir, selectedCoreJar, false)
      .then((res) => {
        const rtUpd = Boolean(
          res.bundledExists && res.updateAvailable && !res.downgradeBlocked
        );
        if ((bgCompEpochRef.current.get(rtCompKey) ?? 0) !== rtEpoch) return;
        const prev = bgInstanceStatusCacheRef.current.get(bgKey) ?? {
          gameUpdate: false,
          runtimeUpdate: false,
        };
        bgInstanceStatusCacheRef.current.set(bgKey, {
          ...prev,
          runtimeUpdate: rtUpd,
        });
        if (bgKeyRef.current === bgKey) {
          patchUpdateAlert({ runtimeUpdate: rtUpd });
        }
      })
      .catch(() => {
        // silent startup check
      });

    if (gameDir) {
      const gameCompKey = `${bgKey}::game`;
      const gameEpoch = bgCompEpochRef.current.get(gameCompKey) ?? 0;
      api
        .checkEnhancedUpdate(gameDir, false)
        .then((res) => {
          const gameUpd = hasEnhancedCoreOrDepsUpdate(res);
          if ((bgCompEpochRef.current.get(gameCompKey) ?? 0) !== gameEpoch) {
            return;
          }
          const prev = bgInstanceStatusCacheRef.current.get(bgKey) ?? {
            gameUpdate: false,
            runtimeUpdate: false,
          };
          bgInstanceStatusCacheRef.current.set(bgKey, {
            ...prev,
            gameUpdate: gameUpd,
          });
          if (bgKeyRef.current === bgKey) {
            patchUpdateAlert({ gameUpdate: gameUpd });
          }
        })
        .catch(() => {
          // silent startup check
        });
    }
  }, [
    dataLoaded,
    activeInstance?.gameDir,
    activeInstance?.selectedCoreJar,
    patchUpdateAlert,
  ]);

  const loadSysPlayerName = useCallback(
    async (gameDir: string, players: PlayerProfileSummary[], version = scanVersion.current) => {
      try {
        const sys = await api.readSysConfig(gameDir);
        if (version !== scanVersion.current) return;
        const sysPlayer = String(sys.raw?.playername || "").trim();
        setLaunchPlayerId(sysPlayer);
        setActivePlayerId((prev) => {
          if (prev && players.some((p) => p.id === prev)) {
            return prev;
          }
          if (sysPlayer && players.some((p) => p.id === sysPlayer)) {
            return sysPlayer;
          }
          return players[0]?.id || "";
        });
      } catch {
        if (version !== scanVersion.current) return;
        setLaunchPlayerId("");
        setActivePlayerId((prev) => {
          if (prev && players.some((p) => p.id === prev)) {
            return prev;
          }
          return players[0]?.id || "";
        });
      }
    },
    []
  );

  const runScan = useCallback(
    async (instanceId: string) => {
      const version = ++scanVersion.current;
      setScanning(true);
      try {
        const res = await api.scanInstance(instanceId);
        if (version !== scanVersion.current) return;
        const freshData = await api.getLauncherData();
        if (version !== scanVersion.current) return;
        const selected = freshData.instances.find(i => i.id === freshData.activeInstanceId) || freshData.instances[0];
        if (selected?.id !== instanceId) return;
        setScan(res);
        setData(freshData);
        await loadSysPlayerName(res.gameDir, res.players, version);
        if (version === scanVersion.current) setPlayerReloadKey((k) => k + 1);
      } catch (e) {
        if (version === scanVersion.current) notify(String(e), true);
      } finally {
        if (version === scanVersion.current) setScanning(false);
      }
    },
    [loadSysPlayerName, notify]
  );

  useEffect(() => {
    setScan(null);
    if (activeInstance?.id) {
      setLaunchPlayerId("");
      setActivePlayerId("");
      runScan(activeInstance.id);
    } else {
      scanVersion.current++;
      setScanning(false);
      setLaunchPlayerId("");
      setActivePlayerId("");
      setPluginUis([]);
    }
  }, [activeInstance?.id, runScan]);

  // Dynamically discover plugin UIs shipped inside installed mod JARs
  useEffect(() => {
    if (!activeInstance?.id) {
      setPluginUis([]);
      return;
    }
    let cancelled = false;
    api
      .listPluginUis(activeInstance.id)
      .then((list) => {
        if (!cancelled) setPluginUis(list);
      })
      .catch(() => {
        if (!cancelled) setPluginUis([]);
      });
    return () => {
      cancelled = true;
    };
  }, [activeInstance, scan, data]);

  const enabledPluginUis = useMemo(() => {
    if (!activeInstance) return [];
    const enabledModIds = new Set(
      activeInstance.mods.filter((m) => m.enabled).map((m) => m.id)
    );
    return pluginUis
      .filter((p) => enabledModIds.has(p.modId))
      .map((p) => ({ ...p, enabled: true }));
  }, [pluginUis, activeInstance]);

  // If the currently open plugin tab is disabled or removed, cleanly switch back
  useEffect(() => {
    if (!tab.startsWith("plugin:")) return;
    const modId = tab.slice("plugin:".length);
    if (!enabledPluginUis.some((p) => p.modId === modId)) {
      setTab(activeInstance ? "mods" : "play");
    }
  }, [tab, enabledPluginUis, activeInstance]);

  const activePluginUi = useMemo(() => {
    if (!tab.startsWith("plugin:")) return null;
    const modId = tab.slice("plugin:".length);
    return enabledPluginUis.find((p) => p.modId === modId) ?? null;
  }, [tab, enabledPluginUis]);

  const resolvePluginLabel = useCallback(
    (plugin: PluginUiDescriptor): string => {
      const mod = activeInstance?.mods.find((m) => m.id === plugin.modId);
      return (
        plugin.name[effectiveLang] ||
        plugin.name.en ||
        Object.values(plugin.name)[0] ||
        mod?.name ||
        plugin.pluginId
      );
    },
    [activeInstance, effectiveLang]
  );

  const handleAddInstance = async () => {
    try {
      const selected = await openDialog({
        directory: true,
        multiple: false,
        title: t.app.selectInstanceFolder,
      });
      if (typeof selected !== "string") return;
      const updated = await api.addGameInstance(selected);
      setData(updated);
      setTab("play");
    } catch (e) {
      notify(String(e), true);
    }
  };

  const handleSwitchInstance = async (id: string) => {
    if (!data) return;
    const updated = await api.saveLauncherData({ ...data, activeInstanceId: id });
    setData(updated);
  };

  const saveInstance = async (next: GameInstance) => {
    try {
      const updated = await api.updateGameInstance(next);
      setData(updated);
      return true;
    } catch (e) {
      notify(String(e), true);
      return false;
    }
  };
  const handleUpdateInstance = async (next: GameInstance) => { await saveInstance(next); };

  const handleRemoveInstance = async () => {
    if (!activeInstance) return;
    try {
      const updated = await api.removeGameInstance(activeInstance.id);
      setData(updated);
      setTab("play");
    } catch (e) {
      notify(String(e), true);
    }
  };

  const handleLanguageChange = async (value: string) => {
    if (!data) return;
    const lang: Language | null = value === "auto" ? null : (value as Language);
    const updated = await api.saveLauncherData({ ...data, language: lang });
    setData(updated);
  };

  const handleLaunch = async (mode: string, bmsFile?: string) => {
    if (!activeInstance) return false;
    try {
      await api.launchGame(activeInstance.id, mode, bmsFile);
      return true;
    } catch (e) {
      notify(String(e), true);
      return false;
    }
  };

  const handleStop = async () => {
    try {
      await api.stopGame();
    } catch (e) {
      notify(String(e), true);
    }
  };

  const handleNavigate = useCallback((next: string) => {
    if (next.startsWith("settings:")) {
      const sub = next.slice("settings:".length) as SettingsSubTab;
      if (sub === "display" || sub === "audio" || sub === "player" || sub === "extra") {
        setSettingsSubTab(sub);
      }
      React.startTransition(() => setTab("settings"));
      return;
    }
    if (next.startsWith("updates:")) {
      const sec = next.slice("updates:".length) as UpdatesSection;
      if (sec === "game" || sec === "launcher" || sec === "runtime" || sec === "mods") {
        setUpdatesSection(sec);
      }
      React.startTransition(() => setTab("updates"));
      return;
    }
    React.startTransition(() => setTab(next as TabId));
  }, []);

  const handleSwitchLaunchPlayer = useCallback(
    async (playerId: string) => {
      if (!activeInstance) return;
      try {
        const sys = await api.switchActivePlayer(activeInstance.gameDir, playerId);
        const verified = String(sys.raw?.playername || "").trim();
        if (!verified || verified !== playerId) {
          throw new Error(t.player.switchVerifyFailed);
        }
        setLaunchPlayerId(verified);
        setActivePlayerId(verified);
        await runScan(activeInstance.id);
        notify(`${t.player.switchedToast}: ${verified}`);
      } catch (e) {
        notify(String(e), true);
        throw e;
      }
    },
    [activeInstance, notify, runScan, t.player.switchVerifyFailed, t.player.switchedToast]
  );

  const handleCreatePlayerProfile = useCallback(
    async (playerId: string, displayName: string | null, activate: boolean) => {
      if (!activeInstance) return;
      try {
        const players = await api.createPlayerProfile(
          activeInstance.gameDir,
          playerId,
          displayName,
          activate
        );
        setScan((prev) => (prev ? { ...prev, players } : prev));
        if (activate) {
          const sys = await api.readSysConfig(activeInstance.gameDir);
          const verified = String(sys.raw?.playername || "").trim();
          if (!verified || verified !== playerId) {
            throw new Error(t.player.switchVerifyFailed);
          }
          setLaunchPlayerId(verified);
          setActivePlayerId(verified);
        } else {
          setActivePlayerId(playerId);
        }
        await runScan(activeInstance.id);
        notify(`${t.player.createdToast}: ${playerId}`);
      } catch (e) {
        notify(String(e), true);
        throw e;
      }
    },
    [activeInstance, notify, runScan, t.player.createdToast, t.player.switchVerifyFailed]
  );

  const handleEnhancedApplied = useCallback(
    async (result: EnhancedApplyResult) => {
      setData(result.launcherData);
      // An instance change already schedules its own scan. A manual update can target another folder.
      if (result.instance.id === activeInstance?.id &&
          result.launcherData.activeInstanceId === activeInstance.id) {
        await runScan(activeInstance.id);
      }
    },
    [activeInstance?.id, runScan]
  );

  const handleEnhancedRolledBack = useCallback(
    async (gameDir: string) => {
      // Rollback never changes the active instance in the backend.
      if (activeInstance && activeInstance.gameDir === gameDir) await runScan(activeInstance.id);
    },
    [activeInstance, runScan]
  );

  const handleRenamePlayerDisplayName = useCallback(
    async (playerId: string, displayName: string) => {
      if (!activeInstance) return;
      try {
        const players = await api.renamePlayerDisplayName(
          activeInstance.gameDir,
          playerId,
          displayName
        );
        setScan((prev) => (prev ? { ...prev, players } : prev));
        setPlayerReloadKey((k) => k + 1);
        notify(`${t.player.renamedToast}: ${displayName.trim()} (${playerId})`);
      } catch (e) {
        notify(String(e), true);
        throw e;
      }
    },
    [activeInstance, notify, t.player.renamedToast]
  );


  const updatesAlertTone = resolveUpdatesNavAlert(updateAlert);
  const updatesAlertLabel =
    updatesAlertTone === "danger"
      ? t.updates.alertGameOrLauncher
      : updatesAlertTone === "warn"
      ? t.updates.alertRuntimeOnly
      : undefined;

  const links: LauncherLink[] = [
    { id: "play", availableWithoutGame: true, label: c.home, icon: <Gamepad2/>, group: "game" },
    { id: "library", label: t.nav.library, icon: <FolderKanban/>, group: "game" },
    { id: "skins", label: t.nav.skins, icon: <Palette/>, group: "game" },
    { id: "settings", label: c.settings, icon: <Sliders/>, group: "game" },
    { id: "mods", label: c.mods, icon: <Puzzle/>, group: "extras",
      badge: activeInstance?.mods.filter(m => m.enabled).length },
    { id: "ir", label: c.ir, icon: <Globe/>, group: "extras", badge: activeInstance?.enabledIrPaths.length },
    { id: "updates", label: c.updates, icon: <DownloadCloud/>, group: "system", availableWithoutGame: true,
      alertTone: updatesAlertTone, alertLabel: updatesAlertLabel },
    { id: "runtime", label: c.runtime, icon: <Cpu/>, group: "system" },
    { id: "logs", label: c.logs, icon: <Terminal/>, group: "system" },
  ];
  if (activeInstance) {
    for (const plugin of enabledPluginUis) {
      const id = "plugin:" + plugin.modId;
      links.push({ id, group: "plugins", label: resolvePluginLabel(plugin),
        detail: plugin.subtitle[effectiveLang] || plugin.subtitle.en,
        icon: renderPluginTabIcon(plugin, tab === id) });
    }
  }

  const waiting = <div role="status" className="desk-wait"><RefreshCw className="animate-spin" size={18}/>{c.loading}</div>;
  if (!data && !loadError) return waiting;
  return (
    <LauncherShell
      data={data} instance={activeInstance} tab={tab} links={links} scanning={scanning}
      language={effectiveLang} theme={theme} sysLocale={sysLocale}
      updaterBusy={updaterBusy} version={launcherVersion}
      running={gameState.running} onNavigate={handleNavigate} onAdd={handleAddInstance} onSwitch={handleSwitchInstance}
      onRescan={() => activeInstance && runScan(activeInstance.id)}
      onChangeLanguage={handleLanguageChange}
      onToggleTheme={() => setTheme(theme === "dark" ? "light" : "dark")}
      notify={notify}
    >
      <Suspense fallback={waiting}>
        {loadError ? (
          <div className="desk-empty">
            <div className="surface-card" role="alert">
              <BrandMark size={48}/>
              <h1>{t.app.error}</h1>
              <p>{loadError}</p>
              <button type="button" className="desk-button fluent-btn-primary" onClick={() => setLoadAttempt(a => a + 1)}>
                <RefreshCw size={16}/>{c.retry}
              </button>
            </div>
          </div>
        ) : tab === "updates" ? (
          <UpdatesView
            t={t}
            language={effectiveLang}
            section={updatesSection}
            onSectionChange={setUpdatesSection}
            onBusyChange={setUpdaterBusy}
            activeInstance={activeInstance}
            gameRunning={gameState.running}
            launcherVersion={launcherVersion}
            enhancedProgress={enhancedProgress}
            launcherProgress={launcherProgress}
            runtimeProgress={runtimeProgress}
            onClearEnhancedProgress={() => setEnhancedProgress(null)}
            onClearLauncherProgress={() => setLauncherProgress(null)}
            onClearRuntimeProgress={() => setRuntimeProgress(null)}
            updateAlert={updateAlert}
            onUpdateAlertPatch={handleExternalUpdateAlertPatch}
            onEnhancedApplied={handleEnhancedApplied}
            onEnhancedRolledBack={handleEnhancedRolledBack}
            savedMirrorBaseUrl={data?.updateMirrorBaseUrl ?? ""}
            onMirrorBaseUrlSaved={(url) =>
              setData((prev) =>
                prev ? { ...prev, updateMirrorBaseUrl: url } : prev
              )
            }
            onLauncherDataUpdated={(next) => setData(next)}
            onRuntimeUpdated={() =>
              activeInstance ? runScan(activeInstance.id) : Promise.resolve()
            }
            onGoToPlay={activeInstance ? () => setTab("play") : undefined}
            notify={notify}
          />
        ) : !activeInstance ? (
          <div className="launch-scroll welcome-scroll">
            <div className="launch-page">
              <section className="launch-cover">
                <div className="launch-banner">
                  <TrackArtwork/>
                  <div className="launch-data">
                    <div className="banner-kicker"><Layers size={16}/>beatoraja Enhanced</div>
                    <div className="title-block"><h1>{t.app.noInstanceTitle}</h1></div>
                    <p>{c.onboarding}</p>
                    <div className="launch-actions">
                      <button type="button" className="launch-action" onClick={() => setTab("updates")}>
                        <DownloadCloud size={18}/>{c.install}
                      </button>
                      <button type="button" className="config-action" onClick={handleAddInstance}>
                        <FolderPlus size={16}/>{c.existing}
                      </button>
                    </div>
                  </div>
                </div>
              </section>
            </div>
          </div>
        ) : (
          <>
            {tab === "play" && (!scan && scanning ? waiting : (
              <PlayView
                key={activeInstance.id}
                language={effectiveLang}
                scanning={scanning}
                t={t}
                instance={activeInstance}
                scan={scan}
                gameState={gameState}
                launchPlayerId={launchPlayerId}
                activePlayerId={activePlayerId}
                onSwitchLaunchPlayer={handleSwitchLaunchPlayer}
                onCreatePlayerProfile={handleCreatePlayerProfile}
                onRenamePlayerDisplayName={handleRenamePlayerDisplayName}
                onUpdateInstance={saveInstance}
                onLaunch={handleLaunch}
                onStop={handleStop}
                onNavigate={handleNavigate}
                notify={notify}
              />
            ))}
            {tab === "mods" && (
              <ModsView
                key={activeInstance.id}
                t={t}
                language={effectiveLang}
                instance={activeInstance}
                gameRunning={gameState.running}
                pluginUis={pluginUis}
                onOpenPluginUi={(modId) => setTab(`plugin:${modId}`)}
                onUpdateInstance={handleUpdateInstance}
                onRescan={() => runScan(activeInstance.id)}
                notify={notify}
              />
            )}
            {tab === "ir" && (
              <IrView
                t={t}
                instance={activeInstance}
                scan={scan}
                activePlayerId={activePlayerId}
                onSelectPlayer={setActivePlayerId}
                onUpdateInstance={handleUpdateInstance}
                onRescan={() => runScan(activeInstance.id)}
                notify={notify}
              />
            )}
            {tab === "skins" && (
              <SkinsView
                t={t}
                instance={activeInstance}
                scan={scan}
                activePlayerId={activePlayerId}
                onSelectPlayer={setActivePlayerId}
                notify={notify}
              />
            )}
            {tab === "settings" && (
              <SettingsView
                t={t}
                instance={activeInstance}
                scan={scan}
                gameRunning={gameState.running}
                subTab={settingsSubTab}
                onSubTabChange={setSettingsSubTab}
                launchPlayerId={launchPlayerId}
                activePlayerId={activePlayerId}
                playerReloadKey={playerReloadKey}
                onSelectPlayer={setActivePlayerId}
                onSwitchLaunchPlayer={handleSwitchLaunchPlayer}
                onCreatePlayerProfile={handleCreatePlayerProfile}
                onRenamePlayerDisplayName={handleRenamePlayerDisplayName}
                onSysConfigUpdated={async () => {
                  if (scan) await loadSysPlayerName(activeInstance.gameDir, scan.players);
                  setPlayerReloadKey((k) => k + 1);
                }}
                notify={notify}
              />
            )}
            {tab === "library" && (
              <LibraryView t={t} instance={activeInstance} notify={notify} />
            )}
            {activePluginUi && (
              <PluginHostView
                key={`${activeInstance.id}:${activePluginUi.modId}`}
                instance={activeInstance}
                plugin={activePluginUi}
                theme={theme}
                language={effectiveLang}
                gameRunning={gameState.running}
                onDataUpdated={(nextData) => setData(nextData)}
                notify={notify}
              />
            )}
            {tab === "runtime" && (
              <RuntimeView
                t={t}
                instance={activeInstance}
                scan={scan}
                activePlayerId={activePlayerId}
                gameRunning={gameState.running}
                runtimeProgress={runtimeProgress}
                onClearRuntimeProgress={() => setRuntimeProgress(null)}
                onBusyChange={setUpdaterBusy}
                onRuntimeAlertChange={handleRuntimeAlertChange}
                onGoToUpdates={() => handleNavigate("updates:runtime")}
                onUpdateInstance={handleUpdateInstance}
                onRemoveInstance={handleRemoveInstance}
                onRescan={() => runScan(activeInstance.id)}
                notify={notify}
              />
            )}
            {tab === "logs" && (
              <LogsView
                t={t}
                instance={activeInstance}
                logs={logs}
                onClearLogs={() => setLogs([])}
                notify={notify}
              />
            )}
          </>
        )}
      </Suspense>
      {toast && (
        <div role={toast.isError ? "alert" : "status"} className={"desk-toast" + (toast.isError ? " is-error" : "")}
          popover="manual" ref={element => {
            if (element && element.isConnected && element.showPopover && !element.matches(":popover-open")) {
              element.showPopover();
            }
          }}>
          {toast.isError ? <AlertCircle size={17}/> : <CheckCircle2 size={17}/>}
          <span>{toast.msg}</span>
        </div>
      )}
    </LauncherShell>
  );
}
