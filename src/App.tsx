import React, { useCallback, useEffect, useLayoutEffect, useMemo, useState } from "react";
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
import { DICT, LANGUAGE_LABELS, detectLanguageFromLocale } from "./i18n";
import type {
  EnhancedApplyResult,
  GameInstance,
  GameScanResult,
  GameStateEvent,
  Language,
  LauncherData,
  LogLineEvent,
  PlayerProfileSummary,
  PluginUiDescriptor,
  UpdaterProgressEvent,
} from "./types";
import { PlayView } from "./views/PlayView";
import { ModsView } from "./views/ModsView";
import { IrView } from "./views/IrView";
import { SkinsView } from "./views/SkinsView";
import { SettingsView } from "./views/SettingsView";
import { LibraryView } from "./views/LibraryView";
import { PluginHostView } from "./views/PluginHostView";
import { RuntimeView } from "./views/RuntimeView";
import { LogsView } from "./views/LogsView";
import { UpdatesView } from "./views/UpdatesView";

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
    return saved === "dark" ? "dark" : "light";
  });
  const [data, setData] = useState<LauncherData | null>(null);
  const [sysLocale, setSysLocale] = useState("zh-CN");
  const [tab, setTab] = useState<TabId>("play");
  const [settingsSubTab, setSettingsSubTab] = useState<SettingsSubTab>("display");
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
  const [scanning, setScanning] = useState(false);
  const [pluginUis, setPluginUis] = useState<PluginUiDescriptor[]>([]);
  const [launcherVersion, setLauncherVersion] = useState("0.1.0");
  const [enhancedProgress, setEnhancedProgress] =
    useState<UpdaterProgressEvent | null>(null);
  const [launcherProgress, setLauncherProgress] =
    useState<UpdaterProgressEvent | null>(null);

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
    Promise.all([
      api.getSystemLocale(),
      api.getLauncherData(),
      api.getGameState(),
      api.getLauncherVersion(),
    ])
      .then(([loc, ld, gs, ver]) => {
        setSysLocale(loc);
        setData(ld);
        setGameState(gs);
        setLauncherVersion(ver);
      })
      .catch((e) => notify(String(e), true));
  }, [notify]);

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
        } else {
          setEnhancedProgress(e.payload);
        }
      }
    );
    return () => {
      unlistenLog.then((f) => f());
      unlistenState.then((f) => f());
      unlistenUpdater.then((f) => f());
    };
  }, []);

  const effectiveLang: Language = useMemo(() => {
    if (data?.language) return data.language;
    return detectLanguageFromLocale(sysLocale);
  }, [data?.language, sysLocale]);

  const t = DICT[effectiveLang];

  const activeInstance: GameInstance | null = useMemo(() => {
    if (!data || data.instances.length === 0) return null;
    return (
      data.instances.find((i) => i.id === data.activeInstanceId) || data.instances[0]
    );
  }, [data]);

  const loadSysPlayerName = useCallback(
    async (gameDir: string, players: PlayerProfileSummary[]) => {
      try {
        const sys = await api.readSysConfig(gameDir);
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
      setScanning(true);
      try {
        const res = await api.scanInstance(instanceId);
        setScan(res);
        const freshData = await api.getLauncherData();
        setData(freshData);
        await loadSysPlayerName(res.gameDir, res.players);
        setPlayerReloadKey((k) => k + 1);
      } catch (e) {
        notify(String(e), true);
      } finally {
        setScanning(false);
      }
    },
    [loadSysPlayerName, notify]
  );

  useEffect(() => {
    if (activeInstance?.id) {
      setLaunchPlayerId("");
      setActivePlayerId("");
      runScan(activeInstance.id);
    } else {
      setScan(null);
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

  const handleUpdateInstance = async (next: GameInstance) => {
    try {
      const updated = await api.updateGameInstance(next);
      setData(updated);
    } catch (e) {
      notify(String(e), true);
    }
  };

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
    if (!activeInstance) return;
    try {
      await api.launchGame(activeInstance.id, mode, bmsFile);
    } catch (e) {
      notify(String(e), true);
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
      setTab("settings");
      return;
    }
    setTab(next as TabId);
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
      await runScan(result.instance.id);
    },
    [runScan]
  );

  const handleEnhancedRolledBack = useCallback(
    async (gameDir: string) => {
      const norm = gameDir.trim().toLowerCase();
      const target =
        data?.instances.find((i) => i.gameDir.trim().toLowerCase() === norm) ||
        activeInstance;
      if (target) {
        await runScan(target.id);
      }
    },
    [data?.instances, activeInstance, runScan]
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

  const navItems: Array<{
    id: TabId;
    label: string;
    icon: React.ComponentType<any>;
    badge?: number;
  }> = [
    { id: "play", label: t.nav.play, icon: Play },
    {
      id: "mods",
      label: t.nav.mods,
      icon: Puzzle,
      badge: activeInstance?.mods.filter((m) => m.enabled).length,
    },
    {
      id: "ir",
      label: t.nav.ir,
      icon: Globe,
      badge: activeInstance?.enabledIrPaths.length,
    },
    { id: "skins", label: t.nav.skins, icon: Palette },
    { id: "settings", label: t.nav.settings, icon: Sliders },
    { id: "library", label: t.nav.library, icon: FolderKanban },
    { id: "runtime", label: t.nav.runtime, icon: Cpu },
    { id: "logs", label: t.nav.logs, icon: Terminal },
  ];

  return (
    <div className="flex h-screen bg-[var(--bg-canvas)] text-[var(--text-primary)] select-none">
      {/* Fluent 2 Mica-style Navigation Sidebar */}
      <aside className="w-[clamp(208px,20vw,236px)] bg-[var(--bg-sidebar)] border-r border-[var(--border-subtle)] flex flex-col shrink-0">
        {/* Brand + Instance Selector */}
        <div className="px-3.5 pt-4 pb-3 space-y-3">
          <div className="flex items-center gap-2.5 px-1">
            <BrandMark size={30} />
            <div className="min-w-0">
              <div className="text-[14px] font-semibold tracking-[-0.01em] text-[var(--text-primary)] leading-tight">
                RajaLauncher
              </div>
              <div className="text-[11px] text-[var(--text-tertiary)] truncate">
                {t.app.subtitle}
              </div>
            </div>
          </div>

          <div className="space-y-1.5">
            {data && data.instances.length > 0 && (
              <div className="flex items-center gap-1">
                <select
                  value={activeInstance?.id || ""}
                  onChange={(e) => handleSwitchInstance(e.target.value)}
                  className="fluent-input flex-1 min-w-0 h-8 px-2.5 text-[12px] font-medium truncate"
                >
                  {data.instances.map((inst) => (
                    <option key={inst.id} value={inst.id}>
                      {inst.name}
                    </option>
                  ))}
                </select>
                {activeInstance && (
                  <button
                    onClick={() => runScan(activeInstance.id)}
                    title={t.app.rescan}
                    className="fluent-btn-secondary w-8 h-8 rounded-[6px] flex items-center justify-center text-[var(--text-secondary)] shrink-0"
                  >
                    <RefreshCw className={`w-3.5 h-3.5 ${scanning ? "animate-spin" : ""}`} />
                  </button>
                )}
              </div>
            )}

            <button
              onClick={handleAddInstance}
              className="w-full h-8 px-2.5 rounded-[6px] text-[12px] font-medium text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-black/[0.045] dark:hover:bg-white/[0.06] flex items-center gap-2 transition"
            >
              <FolderPlus className="w-3.5 h-3.5 text-[var(--accent)]" />
              <span>{t.app.addInstance}</span>
            </button>
          </div>
        </div>

        <div className="mx-3.5 border-t border-[var(--border-subtle)]" />

        {/* Navigation Links */}
        <nav className="flex-1 px-2.5 py-2.5 space-y-0.5 overflow-y-auto">
          {navItems.map((item) => {
            const Icon = item.icon;
            const active = tab === item.id;
            return (
              <button
                key={item.id}
                disabled={!activeInstance}
                onClick={() => setTab(item.id)}
                className={`relative w-full h-9 px-3 rounded-[7px] text-[13px] flex items-center justify-between transition disabled:opacity-40 ${
                  active
                    ? "bg-[var(--bg-surface)] text-[var(--text-primary)] font-medium shadow-[var(--shadow-nav-active)]"
                    : "text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-black/[0.04] dark:hover:bg-white/[0.05] font-normal"
                }`}
              >
                {active && (
                  <span className="absolute left-0 top-2 bottom-2 w-[3px] rounded-full bg-[var(--accent)]" />
                )}
                <span className="flex items-center gap-2.5">
                  <Icon
                    className={`w-4 h-4 ${
                      active ? "text-[var(--accent)]" : "text-[var(--text-tertiary)]"
                    }`}
                  />
                  <span>{item.label}</span>
                </span>
                {item.badge !== undefined && item.badge > 0 && (
                  <span
                    className={`text-[11px] tabular-nums font-medium px-1.5 py-0.5 rounded-full leading-none ${
                      active
                        ? "bg-[var(--accent-soft)] text-[var(--accent-text)]"
                        : "bg-black/[0.055] dark:bg-white/[0.08] text-[var(--text-secondary)]"
                    }`}
                  >
                    {item.badge}
                  </span>
                )}
              </button>
            );
          })}

          {activeInstance && enabledPluginUis.length > 0 && (
            <div className="pt-2.5 mt-2 border-t border-[var(--border-subtle)] space-y-0.5">
              <div className="px-3 pb-1 text-[10px] font-semibold uppercase tracking-[0.06em] text-[var(--text-tertiary)]">
                {t.nav.pluginsSection}
              </div>
              {enabledPluginUis.map((plugin) => {
                const pluginTabId: TabId = `plugin:${plugin.modId}`;
                const active = tab === pluginTabId;
                const label = resolvePluginLabel(plugin);
                const subtitle =
                  plugin.subtitle[effectiveLang] || plugin.subtitle.en || undefined;
                return (
                  <button
                    key={pluginTabId}
                    title={subtitle}
                    onClick={() => setTab(pluginTabId)}
                    className={`relative w-full h-9 px-3 rounded-[7px] text-[13px] flex items-center justify-between transition ${
                      active
                        ? "bg-[var(--bg-surface)] text-[var(--text-primary)] font-medium shadow-[var(--shadow-nav-active)]"
                        : "text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-black/[0.04] dark:hover:bg-white/[0.05] font-normal"
                    }`}
                  >
                    {active && (
                      <span className="absolute left-0 top-2 bottom-2 w-[3px] rounded-full bg-[var(--accent)]" />
                    )}
                    <span className="flex items-center gap-2.5 min-w-0">
                      {renderPluginTabIcon(plugin, active)}
                      <span className="truncate">{label}</span>
                    </span>
                  </button>
                );
              })}
            </div>
          )}

          {/* Utility / Online Installer & Updates (always accessible, even without an instance) */}
          <div className="pt-2.5 mt-2 border-t border-[var(--border-subtle)] space-y-0.5">
            <button
              onClick={() => setTab("updates")}
              className={`relative w-full h-9 px-3 rounded-[7px] text-[13px] flex items-center justify-between transition ${
                tab === "updates"
                  ? "bg-[var(--bg-surface)] text-[var(--text-primary)] font-medium shadow-[var(--shadow-nav-active)]"
                  : "text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-black/[0.04] dark:hover:bg-white/[0.05] font-normal"
              }`}
            >
              {tab === "updates" && (
                <span className="absolute left-0 top-2 bottom-2 w-[3px] rounded-full bg-[var(--accent)]" />
              )}
              <span className="flex items-center gap-2.5">
                <DownloadCloud
                  className={`w-4 h-4 ${
                    tab === "updates"
                      ? "text-[var(--accent)]"
                      : "text-[var(--text-tertiary)]"
                  }`}
                />
                <span>{t.nav.updates}</span>
              </span>
            </button>
          </div>
        </nav>

        {/* Sidebar Footer: Status + Language + Light/Dark Switch */}
        <div className="p-3 border-t border-[var(--border-subtle)] space-y-2">
          <div className="flex items-center justify-between text-[11px] px-1">
            <span className="flex items-center gap-1.5 font-medium">
              <span
                className={`w-2 h-2 rounded-full ${
                  gameState.running
                    ? "bg-emerald-500 animate-pulse"
                    : "bg-slate-400/70"
                }`}
              />
              <span
                className={
                  gameState.running
                    ? "text-[var(--success-text)]"
                    : "text-[var(--text-tertiary)]"
                }
              >
                {gameState.running ? `${t.app.running} · ${gameState.pid}` : t.app.idle}
              </span>
            </span>
            <span className="text-[var(--text-tertiary)] font-mono text-[10px]">
              v{launcherVersion}
            </span>
          </div>

          <div className="flex items-center gap-1.5">
            <div className="fluent-input flex-1 h-8 px-2 flex items-center gap-1.5 min-w-0">
              <Languages className="w-3.5 h-3.5 text-[var(--text-tertiary)] shrink-0" />
              <select
                value={data?.language ?? "auto"}
                onChange={(e) => handleLanguageChange(e.target.value)}
                className="flex-1 min-w-0 bg-transparent text-[12px] text-[var(--text-primary)] focus:outline-none truncate"
              >
                <option value="auto">
                  {t.app.languageAuto} ({LANGUAGE_LABELS[detectLanguageFromLocale(sysLocale)]})
                </option>
                <option value="zh">{LANGUAGE_LABELS.zh}</option>
                <option value="ja">{LANGUAGE_LABELS.ja}</option>
                <option value="en">{LANGUAGE_LABELS.en}</option>
              </select>
            </div>

            <button
              onClick={() => setTheme((prev) => (prev === "light" ? "dark" : "light"))}
              title={theme === "light" ? t.app.themeDark : t.app.themeLight}
              className="fluent-btn-secondary w-8 h-8 rounded-[6px] flex items-center justify-center text-[var(--text-secondary)] shrink-0"
            >
              {theme === "light" ? (
                <Moon className="w-3.5 h-3.5" />
              ) : (
                <Sun className="w-3.5 h-3.5" />
              )}
            </button>
          </div>
        </div>
      </aside>

      {/* Main Workspace */}
      <main className="flex-1 min-w-0 relative overflow-hidden bg-[var(--bg-canvas)]">
        {tab === "updates" ? (
          <UpdatesView
            t={t}
            activeInstance={activeInstance}
            gameRunning={gameState.running}
            launcherVersion={launcherVersion}
            enhancedProgress={enhancedProgress}
            launcherProgress={launcherProgress}
            onClearEnhancedProgress={() => setEnhancedProgress(null)}
            onClearLauncherProgress={() => setLauncherProgress(null)}
            onEnhancedApplied={handleEnhancedApplied}
            onEnhancedRolledBack={handleEnhancedRolledBack}
            onGoToPlay={activeInstance ? () => setTab("play") : undefined}
            notify={notify}
          />
        ) : !activeInstance ? (
          <div className="h-full flex flex-col items-center justify-center p-8 text-center">
            <div className="surface-card max-w-md w-full p-8 flex flex-col items-center">
              <BrandMark size={52} />
              <h1 className="text-[20px] font-semibold text-[var(--text-primary)] mt-5 mb-2">
                {t.app.noInstanceTitle}
              </h1>
              <p className="text-[13px] text-[var(--text-secondary)] mb-6 leading-relaxed">
                {t.app.noInstanceDesc}
              </p>
              <div className="flex flex-col sm:flex-row items-center justify-center gap-2.5 w-full">
                <button
                  onClick={() => setTab("updates")}
                  className="fluent-btn-primary h-10 px-4 rounded-[8px] font-medium text-[13px] flex items-center justify-center gap-2 w-full sm:w-auto"
                >
                  <DownloadCloud className="w-4 h-4 shrink-0" />
                  <span>{t.app.onlineInstallEnhanced}</span>
                </button>
                <button
                  onClick={handleAddInstance}
                  className="fluent-btn-secondary h-10 px-4 rounded-[8px] font-medium text-[13px] flex items-center justify-center gap-2 w-full sm:w-auto"
                >
                  <FolderPlus className="w-4 h-4 text-[var(--accent)] shrink-0" />
                  <span>{t.app.chooseFolder}</span>
                </button>
              </div>
            </div>
          </div>
        ) : (
          <>
            {tab === "play" && (
              <PlayView
                t={t}
                instance={activeInstance}
                scan={scan}
                gameState={gameState}
                launchPlayerId={launchPlayerId}
                activePlayerId={activePlayerId}
                onSwitchLaunchPlayer={handleSwitchLaunchPlayer}
                onCreatePlayerProfile={handleCreatePlayerProfile}
                onRenamePlayerDisplayName={handleRenamePlayerDisplayName}
                onUpdateInstance={handleUpdateInstance}
                onLaunch={handleLaunch}
                onStop={handleStop}
                onNavigate={handleNavigate}
                notify={notify}
              />
            )}
            {tab === "mods" && (
              <ModsView
                t={t}
                instance={activeInstance}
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

        {/* Refined Floating Toast */}
        {toast && (
          <div
            style={{ boxShadow: "var(--shadow-popover)" }}
            className={`fixed top-4 right-5 z-50 px-3.5 py-2.5 rounded-[8px] border text-[12px] font-medium flex items-center gap-2 ${
              toast.isError
                ? "bg-[var(--danger-bg)] border-[var(--danger-border)] text-[var(--danger-text)]"
                : "bg-[var(--bg-surface)] border-[var(--border-default)] text-[var(--text-primary)]"
            }`}
          >
            {toast.isError ? (
              <AlertCircle className="w-4 h-4 shrink-0" />
            ) : (
              <CheckCircle2 className="w-4 h-4 text-[var(--success-text)] shrink-0" />
            )}
            <span>{toast.msg}</span>
          </div>
        )}
      </main>
    </div>
  );
}
