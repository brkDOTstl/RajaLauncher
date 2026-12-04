import React, { useCallback, useEffect, useMemo, useState } from "react";
import { openUrl } from "@tauri-apps/plugin-opener";
import {
  ArrowUpToLine,
  Ban,
  Check,
  Copy,
  ExternalLink,
  ListMusic,
  Monitor,
  QrCode,
  Radio,
  RefreshCw,
  ShieldBan,
  Sliders,
  Table2,
  Trash2,
} from "lucide-react";
import { api, isTauriEnv } from "../api";
import { QrCodeSvg } from "../components/QrCodeSvg";
import { Badge, ExpanderCard, PageHeader, SectionTitle, ToggleSwitch } from "../components/ui";
import type { Translations } from "../i18n";
import type {
  GameInstance,
  GameStateEvent,
  LauncherData,
  SongReqConfig,
  SongReqOverview,
} from "../types";

interface SongRequestViewProps {
  t: Translations;
  instance: GameInstance;
  gameState: GameStateEvent;
  onDataUpdated: (data: LauncherData) => void;
  notify: (msg: string, isError?: boolean) => void;
}

type SubTab = "overview" | "queue" | "tables" | "rules";

const CLEAR_LABELS: Array<{ label: string; tone: "neutral" | "danger" | "warn" | "success" | "accent" }> = [
  { label: "NO PLAY", tone: "neutral" },
  { label: "FAILED", tone: "danger" },
  { label: "ASSIST", tone: "warn" },
  { label: "L-ASSIST", tone: "warn" },
  { label: "EASY", tone: "success" },
  { label: "NORMAL", tone: "accent" },
  { label: "HARD", tone: "neutral" },
  { label: "EX-HARD", tone: "warn" },
  { label: "FULL COMBO", tone: "accent" },
  { label: "PERFECT", tone: "accent" },
  { label: "MAX", tone: "accent" },
];

const DEFAULT_IN_GAME_MENU_KEY = "HOME";

function getInGameMenuKeyOptions(t: Translations): Array<{ value: string; label: string }> {
  return [
    { value: "HOME", label: t.songreq.menuKeyHome },
    { value: "END", label: t.songreq.menuKeyEnd },
    { value: "PAGE_UP", label: "PAGE_UP" },
    { value: "PAGE_DOWN", label: "PAGE_DOWN" },
    { value: "BACKSLASH", label: "BACKSLASH (\\)" },
    { value: "GRAVE", label: "GRAVE (`)" },
    { value: "PAUSE", label: "PAUSE" },
    { value: "INSERT", label: t.songreq.menuKeyInsert },
    { value: "F8", label: "F8" },
    { value: "F9", label: "F9" },
    { value: "F10", label: "F10" },
    { value: "F11", label: "F11" },
    { value: "F12", label: "F12" },
    { value: "NONE", label: t.songreq.menuKeyNone },
  ];
}

function localizeWorkerStatus(raw: string | undefined, t: Translations): string {
  const s = (raw || "").trim();
  if (!s) return t.songreq.statusStandby;
  if (s === "waiting_for_game" || s === "等待游戏启动后生成本局随机点歌码") {
    return t.songreq.statusWaitingGame;
  }
  if (
    s === "未配置公网 Worker 地址（仅本地 OBS / 局域网可用）" ||
    s === "公開リレーURL未設定（ローカルOBS・LAN管理のみ利用可）" ||
    s === "Public relay URL not configured (local OBS / LAN only)"
  ) {
    return t.songreq.statusNoRelay;
  }
  if (
    s === "正在连接公网点歌中转..." ||
    s === "公開リレーに接続中..." ||
    s === "Connecting to public relay..."
  ) {
    return t.songreq.statusConnecting;
  }
  if (
    s === "已连接公网点歌房" ||
    s === "公開リクエストルームに接続済み" ||
    s === "Connected to public request room"
  ) {
    return t.songreq.workerOnline;
  }
  if (
    s === "中转连接已断开，重连中..." ||
    s === "リレー接続が切断されました（再接続中...）" ||
    s === "Relay disconnected, reconnecting..."
  ) {
    return t.songreq.statusReconnecting;
  }
  if (
    s === "中转连接异常，重连中..." ||
    s === "リレー通信エラー（再接続中...）" ||
    s === "Relay error, reconnecting..."
  ) {
    return t.songreq.statusRelayError;
  }
  if (s === "游戏未运行" || s === "ゲーム未起動" || s === "Game not running") {
    return t.songreq.statusGameStopped;
  }
  if (s === "初始化中" || s === "準備中" || s === "Initializing") {
    return t.songreq.statusInitializing;
  }
  for (const prefix of ["连接失败，重试中: ", "接続失敗・再試行中: ", "Connection failed, retrying: "]) {
    if (s.startsWith(prefix)) {
      return `${t.songreq.statusConnectFailed}: ${s.slice(prefix.length)}`;
    }
  }
  for (const prefix of ["中转地址无效: ", "リレーURLが無効です: ", "Invalid relay URL: "]) {
    if (s.startsWith(prefix)) {
      return `${t.songreq.statusInvalidRelay}: ${s.slice(prefix.length)}`;
    }
  }
  return s;
}

function fmtLevelBadge(tag: string, lvl: string): string {
  if (!tag) return lvl;
  if (!lvl) return tag;
  return lvl.startsWith(tag) ? lvl : `${tag}${lvl}`;
}

export const SongRequestView: React.FC<SongRequestViewProps> = ({
  t,
  instance,
  gameState,
  onDataUpdated,
  notify,
}) => {
  const [subTab, setSubTab] = useState<SubTab>("overview");
  const [overview, setOverview] = useState<SongReqOverview | null>(null);
  const [draftConfig, setDraftConfig] = useState<SongReqConfig | null>(null);
  const [loading, setLoading] = useState(true);
  const [saving, setSaving] = useState(false);
  const [copiedKey, setCopiedKey] = useState<string | null>(null);
  const [guideOpen, setGuideOpen] = useState(false);

  const loadOverview = useCallback(
    async (silent = false) => {
      if (!silent) setLoading(true);
      try {
        const res = await api.getSongReqOverview(instance.id);
        setOverview(res);
        setDraftConfig((prev) => (prev && silent ? prev : res.config));
      } catch (e) {
        if (!silent) notify(String(e), true);
      } finally {
        if (!silent) setLoading(false);
      }
    },
    [instance.id, notify]
  );

  useEffect(() => {
    setDraftConfig(null);
    loadOverview(false);
  }, [loadOverview]);

  useEffect(() => {
    const timer = window.setInterval(() => {
      loadOverview(true);
    }, gameState.running ? 2500 : 6000);
    return () => window.clearInterval(timer);
  }, [gameState.running, loadOverview]);

  const handleTogglePlugin = async (enabled: boolean) => {
    try {
      const [nextData, nextOverview] = await api.toggleSongReqMod(instance.id, enabled);
      onDataUpdated(nextData);
      setOverview(nextOverview);
      setDraftConfig(nextOverview.config);
      notify(enabled ? t.songreq.toastMounted : t.songreq.toastUnmounted);
    } catch (e) {
      notify(String(e), true);
    }
  };

  const saveConfig = async (cfgToSave?: SongReqConfig) => {
    const target = cfgToSave || draftConfig;
    if (!target) return;
    setSaving(true);
    try {
      const updated = await api.saveSongReqConfig(instance.id, target);
      setOverview(updated);
      setDraftConfig(updated.config);
      notify(t.songreq.toastSaved);
    } catch (e) {
      notify(String(e), true);
    } finally {
      setSaving(false);
    }
  };

  const runAction = async (
    action: "pin" | "remove" | "clear" | "ban" | "unban" | "rotate",
    payload: Record<string, unknown> = {}
  ) => {
    try {
      await api.songReqAction(instance.id, action, payload);
      await loadOverview(true);
      notify(action === "rotate" ? t.songreq.toastRotated : t.songreq.toastActionDone);
    } catch (e) {
      const rawErr = String(e);
      if (rawErr.includes("Game is not running") || rawErr.includes("游戏当前未运行")) {
        notify(t.songreq.errGameNotRunning, true);
      } else {
        notify(rawErr, true);
      }
    }
  };

  const copyText = (key: string, val: string) => {
    if (!val) return;
    navigator.clipboard.writeText(val).then(() => {
      setCopiedKey(key);
      window.setTimeout(() => setCopiedKey(null), 1600);
    });
  };

  const effectivePort = draftConfig?.port || overview?.port || 2626;
  const obsUrl = useMemo(() => {
    return `http://127.0.0.1:${effectivePort}/overlay`;
  }, [effectivePort]);

  const lanUrl = overview?.lanAdminUrl || `http://${overview?.lanIp || "127.0.0.1"}:${effectivePort}/admin`;
  const publicUrl = overview?.publicViewerUrl || "";
  const cfg = draftConfig || overview?.config;
  const activeObsStyle = cfg?.defaultOverlayStyle || "v1";
  const activeObsMode = cfg?.obsOverlayMode || "all";
  const activeObsResolution = cfg?.obsResolution || "720p";
  const activeObsQrSize = cfg?.obsQrSize ?? 180;
  const currentMenuKey = (cfg?.inGameMenuKey || DEFAULT_IN_GAME_MENU_KEY).trim().toUpperCase();

  const updateField = <K extends keyof SongReqConfig>(key: K, val: SongReqConfig[K]) => {
    if (!cfg) return;
    setDraftConfig({ ...cfg, [key]: val });
  };

  const updateAndSaveObs = (patch: Partial<SongReqConfig>) => {
    if (!cfg) return;
    const nextCfg: SongReqConfig = { ...cfg, ...patch };
    setDraftConfig(nextCfg);
    void saveConfig(nextCfg);
  };

  const updateTableRange = (tableKey: string, patch: { enabled?: boolean; minOrder?: number; maxOrder?: number }) => {
    if (!cfg) return;
    const tbl = overview?.tables.find((t) => t.key === tableKey);
    const maxDefault = tbl && tbl.folders.length > 0 ? tbl.folders[tbl.folders.length - 1].order : 999;
    const prev = cfg.tableRanges[tableKey] || { enabled: true, minOrder: 0, maxOrder: maxDefault };
    setDraftConfig({
      ...cfg,
      tableRanges: {
        ...cfg.tableRanges,
        [tableKey]: { ...prev, ...patch },
      },
    });
  };

  const menuKeyOptions = useMemo(() => getInGameMenuKeyOptions(t), [t]);

  if (loading && !overview) {
    return (
      <div className="p-6 text-[13px] text-[var(--text-secondary)]">{t.songreq.loading}</div>
    );
  }

  return (
    <div className="h-full overflow-y-auto">
    <div className="p-6 max-w-[1060px] mx-auto space-y-5">
      <PageHeader
        title={t.songreq.title}
        subtitle={t.songreq.subtitle}
        actions={
          <div className="flex items-center gap-2.5">
            <Badge tone={overview?.running ? "success" : "neutral"}>
              <span
                className={`w-1.5 h-1.5 rounded-full ${
                  overview?.running ? "bg-[var(--success-text)]" : "bg-[var(--text-tertiary)]"
                }`}
              />
              {overview?.running ? `${t.songreq.statusRunning} :${overview.port}` : t.songreq.statusGameStopped}
            </Badge>
            <button
              type="button"
              onClick={() => loadOverview(false)}
              className="fluent-btn-secondary h-8 px-2.5 rounded-[7px] text-[12px] flex items-center gap-1.5"
            >
              <RefreshCw className="w-3.5 h-3.5" />
              {t.songreq.refresh}
            </button>
          </div>
        }
      />

      {/* Top Activation Card */}
      <div className="fluent-card p-4 flex flex-wrap items-center justify-between gap-4">
        <div className="flex items-center gap-3 min-w-0">
          <div className="w-10 h-10 rounded-[10px] bg-[var(--accent-subtle)] text-[var(--accent)] flex items-center justify-center shrink-0">
            <Radio className="w-5 h-5" />
          </div>
          <div className="min-w-0">
            <div className="text-[14px] font-semibold flex items-center gap-2 flex-wrap">
              <span>{t.songreq.enablePluginTitle}</span>
              {overview?.workerConnected ? (
                <Badge tone="success">{t.songreq.workerOnline}</Badge>
              ) : (
                <Badge tone="neutral">{localizeWorkerStatus(overview?.workerStatusText, t)}</Badge>
              )}
              {currentMenuKey && currentMenuKey !== "NONE" && (
                <Badge tone="accent" className="font-mono">
                  {t.songreq.inGameMenuBadge}: {currentMenuKey}
                </Badge>
              )}
            </div>
            <div className="text-[12px] text-[var(--text-secondary)] mt-0.5">
              {t.songreq.enablePluginDesc}
            </div>
          </div>
        </div>
        <div className="flex items-center gap-3">
          {overview?.running && (
            <button
              type="button"
              onClick={() => runAction("rotate")}
              className="fluent-btn-secondary h-8 px-3 rounded-[7px] text-[12px] font-medium"
            >
              {t.songreq.rotateRoom}
            </button>
          )}
          <ToggleSwitch
            checked={!!overview?.agentEnabled}
            onChange={handleTogglePlugin}
            label={t.songreq.enablePluginAria}
          />
        </div>
      </div>

      {/* Sub-navigation Tabs */}
      <div className="flex items-center gap-1.5 border-b border-[var(--border-subtle)] pb-2 overflow-x-auto">
        {(
          [
            { id: "overview", label: t.songreq.tabOverview, icon: QrCode },
            {
              id: "queue",
              label: `${t.songreq.tabQueue} (${overview?.queue.length || 0})`,
              icon: ListMusic,
            },
            { id: "tables", label: `${t.songreq.tabTables} (${overview?.tables.length || 0})`, icon: Table2 },
            { id: "rules", label: t.songreq.tabRules, icon: Sliders },
          ] as Array<{ id: SubTab; label: string; icon: React.ComponentType<{ className?: string }> }>
        ).map((item) => {
          const Icon = item.icon;
          const active = subTab === item.id;
          return (
            <button
              key={item.id}
              type="button"
              onClick={() => setSubTab(item.id)}
              className={`h-8 px-3.5 rounded-[7px] text-[12.5px] font-medium flex items-center gap-1.5 transition whitespace-nowrap ${
                active
                  ? "bg-[var(--accent-subtle)] text-[var(--accent)]"
                  : "text-[var(--text-secondary)] hover:bg-black/[0.04] dark:hover:bg-white/[0.06]"
              }`}
            >
              <Icon className="w-3.5 h-3.5" />
              {item.label}
            </button>
          );
        })}
      </div>

      {/* Tab 1: Overview & QR Codes & OBS Overlay */}
      {subTab === "overview" && (
        <div className="space-y-4">
          <div className="grid grid-cols-1 md:grid-cols-2 gap-4">
            {/* Public Viewer QR */}
            <div className="fluent-card p-4 flex gap-4 items-center">
              <div className="w-[126px] h-[126px] rounded-[10px] bg-white p-1 border border-[var(--border-subtle)] shrink-0 flex items-center justify-center">
                {publicUrl ? (
                  <QrCodeSvg value={publicUrl} size={118} quietZone={1} />
                ) : (
                  <span className="text-[11px] text-slate-500 text-center px-2">
                    {t.songreq.qrWaitHint}
                  </span>
                )}
              </div>
              <div className="min-w-0 flex-1 space-y-1.5">
                <div className="flex items-center gap-2">
                  <span className="text-[13px] font-semibold">{t.songreq.viewerEntryTitle}</span>
                  {overview?.roomSlug && (
                    <Badge tone="accent" className="font-mono">
                      {overview.roomSlug}
                    </Badge>
                  )}
                </div>
                <p className="text-[11.5px] text-[var(--text-secondary)]">
                  {t.songreq.viewerEntryDesc}
                </p>
                <div className="flex items-center gap-1.5 pt-1">
                  <input
                    readOnly
                    value={publicUrl || t.songreq.viewerUrlPlaceholder}
                    className="fluent-input h-7 px-2 text-[11px] font-mono flex-1 min-w-0"
                  />
                  <button
                    type="button"
                    disabled={!publicUrl}
                    onClick={() => copyText("pub", publicUrl)}
                    className="fluent-btn-secondary h-7 px-2 rounded-[6px] text-[11px] flex items-center gap-1 disabled:opacity-40"
                  >
                    {copiedKey === "pub" ? <Check className="w-3 h-3" /> : <Copy className="w-3 h-3" />}
                    {t.songreq.copy}
                  </button>
                </div>
              </div>
            </div>

            {/* LAN Admin QR */}
            <div className="fluent-card p-4 flex gap-4 items-center">
              <div className="w-[126px] h-[126px] rounded-[10px] bg-white p-1 border border-[var(--border-subtle)] shrink-0 flex items-center justify-center">
                <QrCodeSvg value={lanUrl} size={118} quietZone={1} />
              </div>
              <div className="min-w-0 flex-1 space-y-1.5">
                <div className="flex items-center gap-2">
                  <span className="text-[13px] font-semibold">{t.songreq.lanAdminTitle}</span>
                  <Badge tone="warn" className="font-mono">
                    PIN: {cfg?.lanPin || "----"}
                  </Badge>
                </div>
                <p className="text-[11.5px] text-[var(--text-secondary)]">
                  {t.songreq.lanAdminDesc}
                </p>
                <div className="flex items-center gap-1.5 pt-1">
                  <input
                    readOnly
                    value={lanUrl}
                    className="fluent-input h-7 px-2 text-[11px] font-mono flex-1 min-w-0"
                  />
                  <button
                    type="button"
                    onClick={() => copyText("lan", lanUrl)}
                    className="fluent-btn-secondary h-7 px-2 rounded-[6px] text-[11px] flex items-center gap-1"
                  >
                    {copiedKey === "lan" ? <Check className="w-3 h-3" /> : <Copy className="w-3 h-3" />}
                    {t.songreq.copy}
                  </button>
                  <button
                    type="button"
                    onClick={() => {
                      if (!overview?.running) {
                        notify(t.songreq.errStartGameFirst, true);
                        return;
                      }
                      const target = `http://127.0.0.1:${effectivePort}/admin`;
                      if (isTauriEnv()) {
                        openUrl(target).catch(() => window.open(target, "_blank"));
                      } else {
                        window.open(target, "_blank");
                      }
                    }}
                    className="fluent-btn-secondary h-7 px-2 rounded-[6px] text-[11px]"
                    title={t.songreq.openAdminTitle}
                  >
                    <ExternalLink className="w-3 h-3" />
                  </button>
                </div>
              </div>
            </div>
          </div>

          {/* OBS Browser Source Builder */}
          <div className="fluent-card p-4 space-y-3">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="flex items-center gap-2">
                <Monitor className="w-4 h-4 text-[var(--accent)]" />
                <span className="text-[13.5px] font-semibold">{t.songreq.obsTitle}</span>
              </div>
              <span className="text-[11.5px] text-[var(--text-secondary)]">
                {t.songreq.obsHint}
              </span>
            </div>

            <div className="flex flex-wrap items-center gap-x-4 gap-y-2 text-[12px]">
              <div className="flex items-center gap-1.5 flex-wrap">
                <span className="text-[var(--text-secondary)]">{t.songreq.obsStyleLabel}</span>
                {(
                  [
                    { id: "v1", label: t.songreq.obsStyleV1 },
                    { id: "v2", label: t.songreq.obsStyleV2 },
                    { id: "v3", label: t.songreq.obsStyleV3 },
                  ] as const
                ).map((s) => (
                  <button
                    key={s.id}
                    type="button"
                    disabled={saving || !cfg}
                    onClick={() => updateAndSaveObs({ defaultOverlayStyle: s.id })}
                    className={`h-7 px-2.5 rounded-[6px] border text-[11.5px] font-medium transition ${
                      activeObsStyle === s.id
                        ? "border-[var(--accent)] bg-[var(--accent-subtle)] text-[var(--accent)]"
                        : "border-[var(--border-subtle)] text-[var(--text-secondary)]"
                    }`}
                  >
                    {s.label}
                  </button>
                ))}
              </div>
              <div className="flex items-center gap-1.5 flex-wrap">
                <span className="text-[var(--text-secondary)]">{t.songreq.obsModeLabel}</span>
                {(
                  [
                    { id: "all", label: t.songreq.obsModeAll },
                    { id: "queue", label: t.songreq.obsModeQueue },
                    { id: "qr", label: t.songreq.obsModeQr },
                  ] as const
                ).map((m) => (
                  <button
                    key={m.id}
                    type="button"
                    disabled={saving || !cfg}
                    onClick={() => updateAndSaveObs({ obsOverlayMode: m.id })}
                    className={`h-7 px-2.5 rounded-[6px] border text-[11.5px] font-medium transition ${
                      activeObsMode === m.id
                        ? "border-[var(--accent)] bg-[var(--accent-subtle)] text-[var(--accent)]"
                        : "border-[var(--border-subtle)] text-[var(--text-secondary)]"
                    }`}
                  >
                    {m.label}
                  </button>
                ))}
              </div>
              <div className="flex items-center gap-1.5 flex-wrap">
                <span className="text-[var(--text-secondary)]">{t.songreq.obsResLabel}</span>
                {(
                  [
                    { id: "compact", label: t.songreq.obsResCompact, qr: 132 },
                    { id: "720p", label: "720p 540×720", qr: 180 },
                    { id: "1080p", label: "1080p 720×1080", qr: 240 },
                  ] as const
                ).map((r) => (
                  <button
                    key={r.id}
                    type="button"
                    disabled={saving || !cfg}
                    onClick={() => updateAndSaveObs({ obsResolution: r.id, obsQrSize: r.qr })}
                    className={`h-7 px-2.5 rounded-[6px] border text-[11.5px] font-medium transition ${
                      activeObsResolution === r.id
                        ? "border-[var(--accent)] bg-[var(--accent-subtle)] text-[var(--accent)]"
                        : "border-[var(--border-subtle)] text-[var(--text-secondary)]"
                    }`}
                  >
                    {r.label}
                  </button>
                ))}
              </div>
              <label className="flex items-center gap-1.5 text-[var(--text-secondary)]">
                {t.songreq.obsQrBaseSize}
                <input
                  key={instance.id + ":" + activeObsQrSize}
                  aria-label={t.songreq.obsQrBaseSize}
                  type="number"
                  min={100}
                  max={320}
                  defaultValue={activeObsQrSize}
                  disabled={saving || !cfg}
                  className="fluent-input h-7 w-20 px-2 text-[12px] font-mono tabular-nums"
                  onBlur={(event) => {
                    const requested = event.currentTarget.valueAsNumber;
                    const size = Number.isFinite(requested)
                      ? Math.max(100, Math.min(320, Math.round(requested)))
                      : activeObsQrSize;
                    event.currentTarget.value = String(size);
                    if (size !== activeObsQrSize) updateAndSaveObs({ obsQrSize: size });
                  }}
                  onKeyDown={(event) => {
                    if (event.key === "Enter") event.currentTarget.blur();
                  }}
                />
                px
              </label>
            </div>

            <div className="flex items-center gap-2">
              <input readOnly value={obsUrl} className="fluent-input h-8 px-3 text-[12px] font-mono flex-1 min-w-0" />
              <button
                type="button"
                onClick={() => copyText("obs", obsUrl)}
                className="fluent-btn-primary h-8 px-3.5 rounded-[7px] text-[12px] flex items-center gap-1.5"
              >
                {copiedKey === "obs" ? <Check className="w-3.5 h-3.5" /> : <Copy className="w-3.5 h-3.5" />}
                {t.songreq.copyObsUrl}
              </button>
            </div>
            <div className="flex flex-wrap items-center gap-2">
              {[
                { mode: "qr", label: t.songreq.copyQrSource },
                { mode: "queue", label: t.songreq.copyQueueSource },
              ].map(({ mode, label }) => (
                <button
                  key={mode}
                  type="button"
                  onClick={() => copyText(mode, obsUrl + "?mode=" + mode)}
                  className="fluent-btn-secondary h-8 px-3 rounded-[7px] text-[12px] flex items-center gap-1.5"
                >
                  {copiedKey === mode ? <Check className="w-3.5 h-3.5" /> : <Copy className="w-3.5 h-3.5" />}
                  {label}
                </button>
              ))}
              <span className="text-[11.5px] text-[var(--text-secondary)]">
                {t.songreq.obsSplitHint}
              </span>
            </div>
            <p className="text-[11px] text-[var(--text-tertiary)]">
              {t.songreq.obsScaleNote}
            </p>
          </div>
        </div>
      )}

      {/* Tab 2: Live Queue & Blacklist */}
      {subTab === "queue" && (
        <div className="space-y-4">
          {overview?.lastResult && (
            <div className="fluent-card p-3.5 flex items-center justify-between gap-3">
              <div className="flex items-center gap-2.5 min-w-0">
                <Badge tone={CLEAR_LABELS[overview.lastResult.clear]?.tone || "neutral"}>
                  {CLEAR_LABELS[overview.lastResult.clear]?.label || "NO PLAY"}
                </Badge>
                <div className="min-w-0">
                  <div className="text-[13px] font-semibold truncate">
                    {t.songreq.lastPlayedPrefix}[{fmtLevelBadge(overview.lastResult.tableTag, overview.lastResult.tableLevel)}]{" "}
                    {overview.lastResult.title}
                  </div>
                  <div className="text-[11.5px] text-[var(--text-secondary)]">
                    {t.songreq.requesterPrefix}{overview.lastResult.requesterName} · BP {overview.lastResult.minbp} · EX{" "}
                    {overview.lastResult.exscore}
                  </div>
                </div>
              </div>
            </div>
          )}

          <div className="fluent-card p-4 space-y-3">
            <div className="flex items-center justify-between">
              <SectionTitle>{t.songreq.liveQueueTitle} ({overview?.queue.length || 0})</SectionTitle>
              <button
                type="button"
                disabled={!overview?.queue.length || !overview?.running}
                onClick={() => runAction("clear")}
                className="fluent-btn-secondary h-7 px-2.5 rounded-[6px] text-[11.5px] text-[var(--danger-text)] disabled:opacity-40"
              >
                {t.songreq.clearQueue}
              </button>
            </div>
            {overview?.queue && overview.queue.length > 0 ? (
              <div className="space-y-2">
                {overview.queue.map((item, idx) => (
                  <div
                    key={item.id}
                    className="flex items-center justify-between gap-3 p-2.5 rounded-[8px] border border-[var(--border-subtle)] bg-black/[0.02] dark:bg-white/[0.02]"
                  >
                    <div className="min-w-0 flex-1">
                      <div className="flex items-center gap-2">
                        <span className="text-[11px] font-mono text-[var(--text-tertiary)]">
                          #{idx + 1}
                        </span>
                        <Badge tone="accent">
                          {fmtLevelBadge(item.tableTag, item.tableLevel)}
                        </Badge>
                        {item.pinned && <Badge tone="warn">{t.songreq.pinnedBadge}</Badge>}
                        <span className="text-[13px] font-medium truncate">{item.title}</span>
                      </div>
                      <div className="text-[11.5px] text-[var(--text-secondary)] mt-0.5">
                        {t.songreq.requesterPrefix}{item.requesterName} · BPM {item.bpm} · {item.notes} notes
                      </div>
                    </div>
                    <div className="flex items-center gap-1.5 shrink-0">
                      <button
                        type="button"
                        title={t.songreq.pinAction}
                        onClick={() => runAction("pin", { id: item.id })}
                        className="fluent-btn-secondary h-7 px-2 rounded-[6px] text-[11.5px] flex items-center gap-1"
                      >
                        <ArrowUpToLine className="w-3 h-3" />
                        {t.songreq.pinAction}
                      </button>
                      <button
                        type="button"
                        title={t.songreq.removeActionTitle}
                        onClick={() => runAction("remove", { id: item.id })}
                        className="fluent-btn-secondary h-7 px-2 rounded-[6px] text-[11.5px] flex items-center gap-1"
                      >
                        <Trash2 className="w-3 h-3" />
                        {t.songreq.removeAction}
                      </button>
                      <button
                        type="button"
                        title={t.songreq.banActionTitle}
                        onClick={() => runAction("ban", { id: item.id, reason: t.songreq.defaultBanReason })}
                        className="fluent-btn-secondary h-7 px-2 rounded-[6px] text-[11.5px] text-[var(--danger-text)] flex items-center gap-1"
                      >
                        <Ban className="w-3 h-3" />
                        {t.songreq.banAction}
                      </button>
                    </div>
                  </div>
                ))}
              </div>
            ) : (
              <div className="py-6 text-center text-[12.5px] text-[var(--text-secondary)]">
                {overview?.running ? t.songreq.queueEmptyRunning : t.songreq.queueEmptyStopped}
              </div>
            )}
          </div>

          <div className="fluent-card p-4 space-y-3">
            <div className="flex items-center gap-2">
              <ShieldBan className="w-4 h-4 text-[var(--danger-text)]" />
              <SectionTitle>{t.songreq.blacklistTitle} ({overview?.blacklist.length || 0})</SectionTitle>
            </div>
            {overview?.blacklist && overview.blacklist.length > 0 ? (
              <div className="space-y-2">
                {overview.blacklist.map((b, i) => (
                  <div
                    key={`${b.fingerprintHash}_${i}`}
                    className="flex items-center justify-between gap-3 p-2.5 rounded-[8px] border border-[var(--border-subtle)]"
                  >
                    <div className="min-w-0">
                      <div className="text-[13px] font-medium">{b.nickname}</div>
                      <div className="text-[11px] font-mono text-[var(--text-secondary)]">
                        {t.songreq.fingerprintLabel}: {b.fingerprintHash.slice(0, 14) || "-"} · {t.songreq.ipHashLabel}: {b.ipHash.slice(0, 12) || "-"} ·{" "}
                        {b.reason}
                      </div>
                    </div>
                    <button
                      type="button"
                      onClick={() =>
                        runAction("unban", { fingerprintHash: b.fingerprintHash, ipHash: b.ipHash })
                      }
                      className="fluent-btn-secondary h-7 px-2.5 rounded-[6px] text-[11.5px]"
                    >
                      {t.songreq.unbanAction}
                    </button>
                  </div>
                ))}
              </div>
            ) : (
              <div className="text-[12px] text-[var(--text-secondary)]">{t.songreq.blacklistEmpty}</div>
            )}
          </div>
        </div>
      )}

      {/* Tab 3: Difficulty Table Ranges */}
      {subTab === "tables" && cfg && (
        <div className="fluent-card p-4 space-y-3">
          <div className="flex items-center justify-between gap-3">
            <div>
              <SectionTitle>{t.songreq.tablesTitle} ({overview?.tables.length || 0})</SectionTitle>
              <p className="text-[12px] text-[var(--text-secondary)]">
                {t.songreq.tablesDesc}
              </p>
            </div>
            <button
              type="button"
              disabled={saving}
              onClick={() => saveConfig()}
              className="fluent-btn-primary h-8 px-3.5 rounded-[7px] text-[12px] font-medium shrink-0"
            >
              {saving ? t.songreq.saving : t.songreq.saveTables}
            </button>
          </div>
          <div className="space-y-2">
            {(overview?.tables || []).map((tItem) => {
              const maxF = tItem.folders.length > 0 ? tItem.folders[tItem.folders.length - 1].order : 999;
              const tr = cfg.tableRanges[tItem.key] || { enabled: true, minOrder: 0, maxOrder: maxF };
              return (
                <div
                  key={tItem.key}
                  className="flex flex-wrap items-center justify-between gap-3 p-2.5 rounded-[8px] border border-[var(--border-subtle)]"
                >
                  <label className="flex items-center gap-2.5 cursor-pointer min-w-[200px] flex-1">
                    <input
                      type="checkbox"
                      checked={tr.enabled !== false}
                      onChange={(e) => updateTableRange(tItem.key, { enabled: e.target.checked })}
                      className="w-4 h-4 accent-[var(--accent)]"
                    />
                    <span className="text-[13px] font-medium">{tItem.name}</span>
                    <Badge tone="neutral">{tItem.tag}</Badge>
                  </label>
                  <div className="flex items-center gap-2 text-[12px]">
                    <select
                      value={tr.minOrder}
                      onChange={(e) => updateTableRange(tItem.key, { minOrder: Math.max(0, Number(e.target.value)) })}
                      className="fluent-input h-7 px-2 text-[12px]"
                    >
                      {tItem.folders.map((f) => (
                        <option key={f.order} value={f.order}>
                          {fmtLevelBadge(tItem.tag, f.name)} ({f.songCount})
                        </option>
                      ))}
                    </select>
                    <span className="text-[var(--text-tertiary)]">~</span>
                    <select
                      value={Math.min(tr.maxOrder, maxF)}
                      onChange={(e) => updateTableRange(tItem.key, { maxOrder: Math.max(0, Number(e.target.value)) })}
                      className="fluent-input h-7 px-2 text-[12px]"
                    >
                      {tItem.folders.map((f) => (
                        <option key={f.order} value={f.order}>
                          {fmtLevelBadge(tItem.tag, f.name)} ({f.songCount})
                        </option>
                      ))}
                    </select>
                  </div>
                </div>
              );
            })}
          </div>
        </div>
      )}

      {/* Tab 4: Rules & Worker Deployment */}
      {subTab === "rules" && cfg && (
        <div className="space-y-4">
          <div className="fluent-card p-4 space-y-4">
            <div className="flex items-center justify-between">
              <SectionTitle>{t.songreq.rulesTitle}</SectionTitle>
              <button
                type="button"
                disabled={saving}
                onClick={() => saveConfig()}
                className="fluent-btn-primary h-8 px-4 rounded-[7px] text-[12px] font-medium"
              >
                {saving ? t.songreq.saving : t.songreq.saveAndSync}
              </button>
            </div>

            <div className="grid grid-cols-1 md:grid-cols-3 gap-3 text-[12px]">
              <label className="space-y-1">
                <span className="text-[var(--text-secondary)]">{t.songreq.workerUrlLabel}</span>
                <input
                  value={cfg.workerPublicUrl}
                  onChange={(e) => updateField("workerPublicUrl", e.target.value)}
                  placeholder="https://req.otogame-lab.com"
                  className="fluent-input w-full h-8 px-2.5 font-mono"
                />
              </label>
              <label className="space-y-1">
                <span className="text-[var(--text-secondary)]">{t.songreq.portLabel}</span>
                <input
                  type="number"
                  min={1024}
                  max={65535}
                  value={cfg.port}
                  onChange={(e) =>
                    updateField("port", Math.min(65535, Math.max(1024, Number(e.target.value) || 2626)))
                  }
                  className="fluent-input w-full h-8 px-2.5 font-mono"
                />
              </label>
              <label className="space-y-1">
                <span className="text-[var(--text-secondary)]">{t.songreq.lanPinLabel}</span>
                <input
                  value={cfg.lanPin}
                  onChange={(e) => updateField("lanPin", e.target.value)}
                  placeholder={t.songreq.lanPinPlaceholder}
                  className="fluent-input w-full h-8 px-2.5 font-mono"
                />
              </label>

              <label className="space-y-1 md:col-span-3">
                <span className="text-[var(--text-secondary)]">
                  {t.songreq.menuKeyLabel}
                </span>
                <select
                  value={currentMenuKey}
                  onChange={(e) => updateField("inGameMenuKey", e.target.value)}
                  className="fluent-input w-full md:w-[320px] h-8 px-2.5 font-mono"
                >
                  {!menuKeyOptions.some((opt) => opt.value === currentMenuKey) && (
                    <option value={currentMenuKey}>{currentMenuKey}{t.songreq.menuKeyCustomSuffix}</option>
                  )}
                  {menuKeyOptions.map((opt) => (
                    <option key={opt.value} value={opt.value}>
                      {opt.label}
                    </option>
                  ))}
                </select>
              </label>

              <label className="space-y-1">
                <span className="text-[var(--text-secondary)]">{t.songreq.maxQueueLabel}</span>
                <input
                  type="number"
                  min={1}
                  value={cfg.maxQueueSize}
                  onChange={(e) => updateField("maxQueueSize", Math.max(1, Number(e.target.value) || 1))}
                  className="fluent-input w-full h-8 px-2.5"
                />
              </label>
              <label className="space-y-1">
                <span className="text-[var(--text-secondary)]">{t.songreq.maxPerUserLabel}</span>
                <input
                  type="number"
                  min={1}
                  value={cfg.maxPerUser}
                  onChange={(e) => updateField("maxPerUser", Math.max(1, Number(e.target.value) || 1))}
                  className="fluent-input w-full h-8 px-2.5"
                />
              </label>
              <label className="space-y-1">
                <span className="text-[var(--text-secondary)]">{t.songreq.cooldownLabel}</span>
                <input
                  type="number"
                  min={0}
                  value={cfg.cooldownSec}
                  onChange={(e) => updateField("cooldownSec", Math.max(0, Number(e.target.value) || 0))}
                  className="fluent-input w-full h-8 px-2.5"
                />
              </label>

              <label className="space-y-1">
                <span className="text-[var(--text-secondary)]">{t.songreq.notesMinLabel}</span>
                <input
                  type="number"
                  min={0}
                  value={cfg.notesMin}
                  onChange={(e) => updateField("notesMin", Math.max(0, Number(e.target.value) || 0))}
                  className="fluent-input w-full h-8 px-2.5"
                />
              </label>
              <label className="space-y-1">
                <span className="text-[var(--text-secondary)]">{t.songreq.notesMaxLabel}</span>
                <input
                  type="number"
                  min={0}
                  value={cfg.notesMax}
                  onChange={(e) => updateField("notesMax", Math.max(0, Number(e.target.value) || 0))}
                  className="fluent-input w-full h-8 px-2.5"
                />
              </label>
              <label className="space-y-1">
                <span className="text-[var(--text-secondary)]">{t.songreq.bpmMaxLabel}</span>
                <input
                  type="number"
                  min={0}
                  value={cfg.bpmMax}
                  onChange={(e) => updateField("bpmMax", Math.max(0, Number(e.target.value) || 0))}
                  className="fluent-input w-full h-8 px-2.5"
                />
              </label>

              <label className="space-y-1">
                <span className="text-[var(--text-secondary)]">{t.songreq.lnPolicyLabel}</span>
                <select
                  value={cfg.lnPolicy}
                  onChange={(e) => updateField("lnPolicy", e.target.value as SongReqConfig["lnPolicy"])}
                  className="fluent-input w-full h-8 px-2.5"
                >
                  <option value="allow">{t.songreq.policyAllow}</option>
                  <option value="ban">{t.songreq.lnBan}</option>
                  <option value="only">{t.songreq.lnOnly}</option>
                </select>
              </label>
              <label className="space-y-1">
                <span className="text-[var(--text-secondary)]">{t.songreq.minePolicyLabel}</span>
                <select
                  value={cfg.minePolicy}
                  onChange={(e) => updateField("minePolicy", e.target.value as SongReqConfig["minePolicy"])}
                  className="fluent-input w-full h-8 px-2.5"
                >
                  <option value="allow">{t.songreq.policyAllow}</option>
                  <option value="ban">{t.songreq.mineBan}</option>
                </select>
              </label>
              <label className="space-y-1">
                <span className="text-[var(--text-secondary)]">{t.songreq.soflanPolicyLabel}</span>
                <select
                  value={cfg.soflanPolicy}
                  onChange={(e) =>
                    updateField("soflanPolicy", e.target.value as SongReqConfig["soflanPolicy"])
                  }
                  className="fluent-input w-full h-8 px-2.5"
                >
                  <option value="allow">{t.songreq.policyAllow}</option>
                  <option value="ban">{t.songreq.soflanBan}</option>
                </select>
              </label>
            </div>

            <div className="flex flex-wrap items-center gap-4 pt-2 border-t border-[var(--border-subtle)] text-[12px]">
              <label className="flex items-center gap-2">
                <input
                  type="checkbox"
                  checked={cfg.autoRemoveOnFinish}
                  onChange={(e) => updateField("autoRemoveOnFinish", e.target.checked)}
                  className="w-4 h-4 accent-[var(--accent)]"
                />
                <span>{t.songreq.autoRemoveLabel}</span>
              </label>
              {cfg.autoRemoveOnFinish && (
                <label className="flex items-center gap-2">
                  <input
                    type="checkbox"
                    checked={cfg.removeOnlyOnClear}
                    onChange={(e) => updateField("removeOnlyOnClear", e.target.checked)}
                    className="w-4 h-4 accent-[var(--accent)]"
                  />
                  <span>{t.songreq.removeOnlyOnClearLabel}</span>
                </label>
              )}
            </div>
          </div>

          <ExpanderCard
            icon={<Radio className="w-4 h-4 text-[var(--accent)]" />}
            title={t.songreq.advancedTitle}
            subtitle={t.songreq.advancedSubtitle}
            open={guideOpen}
            onToggle={() => setGuideOpen((v) => !v)}
          >
            <ol className="list-decimal pl-5 space-y-1.5 text-[12px] text-[var(--text-secondary)]">
              <li>
                {t.songreq.advancedStep1Prefix}
                <code className="px-1 py-0.5 rounded bg-black/10 dark:bg-white/10">song-request-worker</code>
                {t.songreq.advancedStep1Suffix}
              </li>
              <li>
                {t.songreq.advancedStep2Prefix}
                <code className="px-1 py-0.5 rounded bg-black/10 dark:bg-white/10">npx wrangler deploy</code>
                {t.songreq.advancedStep2Suffix}
              </li>
              <li>{t.songreq.advancedStep3}</li>
            </ol>
          </ExpanderCard>
        </div>
      )}
    </div>
    </div>
  );
};
