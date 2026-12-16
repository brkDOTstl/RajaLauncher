import React, { useCallback, useEffect, useMemo, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { openUrl } from "@tauri-apps/plugin-opener";
import {
  FolderPlus,
  Trash2,
  Save,
  Plus,
  Search,
  CheckCircle2,
  XCircle,
  Zap,
  RefreshCw,
  Database,
  PackagePlus,
  Table2,
  ExternalLink,
  Loader2,
  DownloadCloud,
  Sparkles,
  Power,
  FolderOpen,
} from "lucide-react";
import { api, isTauriEnv } from "../api";
import { Badge, PageHeader, SectionTitle } from "../components/ui";
import { POPULAR_TABLES } from "../data/presets";
import type { Translations } from "../i18n";
import type {
  EverythingStatus,
  GameInstance,
  SongDbStats,
  SongScanProgressEvent,
  TableEntryInfo,
  TableUpdateCheckResult,
  TableUpdateProgressEvent,
} from "../types";

interface Props {
  t: Translations;
  instance: GameInstance;
  notify: (msg: string, isError?: boolean) => void;
}

type LibrarySubTab = "songs" | "tables";
type TableFilter = "all" | "missing" | "updates";

export const LibraryView: React.FC<Props> = ({ t, instance, notify }) => {
  const [subTab, setSubTab] = useState<LibrarySubTab>("tables");
  const [bmsRoots, setBmsRoots] = useState<string[]>([]);
  const [tableDir, setTableDir] = useState("table");
  const [tables, setTables] = useState<string[]>([]);
  const [tableInfos, setTableInfos] = useState<TableEntryInfo[]>([]);
  const [checkMap, setCheckMap] = useState<Record<string, TableUpdateCheckResult>>({});
  const [tableFilter, setTableFilter] = useState<TableFilter>("all");
  const [search, setSearch] = useState("");
  const [newUrl, setNewUrl] = useState("");
  const [saving, setSaving] = useState(false);

  // Table update / check state
  const [checkingTables, setCheckingTables] = useState(false);
  const [updatingTables, setUpdatingTables] = useState(false);
  const [updatingSingleUrl, setUpdatingSingleUrl] = useState<string | null>(null);
  const [tableProgress, setTableProgress] = useState<TableUpdateProgressEvent | null>(null);

  // SongDB & Everything state
  const [dbStats, setDbStats] = useState<SongDbStats | null>(null);
  const [evStatus, setEvStatus] = useState<EverythingStatus | null>(null);
  const [scanningSongs, setScanningSongs] = useState(false);
  const [scanProgress, setScanProgress] = useState<SongScanProgressEvent | null>(null);
  const [packTargetRoot, setPackTargetRoot] = useState("");
  const [importingPack, setImportingPack] = useState(false);

  const refreshTableInfos = useCallback(
    async (urls: string[], tDir: string) => {
      try {
        const infos = await api.inspectTables(instance.gameDir, urls, tDir);
        setTableInfos(infos);
      } catch (e) {
        notify(String(e), true);
      }
    },
    [instance.gameDir, notify]
  );

  const refreshSongStats = useCallback(
    async (roots: string[]) => {
      try {
        const [stats, ev] = await Promise.all([
          api.getSongdbStats(instance.gameDir, roots),
          api.getEverythingStatus(),
        ]);
        setDbStats(stats);
        setEvStatus(ev);
      } catch (e) {
        notify(String(e), true);
      }
    },
    [instance.gameDir, notify]
  );

  useEffect(() => {
    api
      .readSysConfig(instance.gameDir)
      .then((res) => {
        const roots: string[] = Array.isArray(res.raw?.bmsroot) ? res.raw.bmsroot : [];
        const tbls: string[] = Array.isArray(res.raw?.tableURL) ? res.raw.tableURL : [];
        const tDir: string =
          typeof res.raw?.tablepath === "string" && res.raw.tablepath.trim()
            ? res.raw.tablepath
            : "table";
        setBmsRoots(roots);
        setTables(tbls);
        setTableDir(tDir);
        setPackTargetRoot((prev) => prev || roots[0] || "");
        refreshTableInfos(tbls, tDir);
        refreshSongStats(roots);
      })
      .catch((e) => notify(String(e), true));
  }, [instance.gameDir, refreshTableInfos, refreshSongStats, notify]);

  useEffect(() => {
    if (!isTauriEnv()) return;
    const u1 = listen<TableUpdateProgressEvent>("table-progress", (e) => {
      setTableProgress(e.payload);
    });
    const u2 = listen<SongScanProgressEvent>("song-scan-progress", (e) => {
      setScanProgress(e.payload);
    });
    return () => {
      u1.then((f) => f());
      u2.then((f) => f());
    };
  }, []);

  const addRootFolder = async () => {
    const selected = await openDialog({ directory: true, multiple: false });
    if (typeof selected === "string" && !bmsRoots.includes(selected)) {
      const next = [...bmsRoots, selected];
      setBmsRoots(next);
      if (!packTargetRoot) setPackTargetRoot(selected);
      refreshSongStats(next);
    }
  };

  const removeRoot = (path: string) => {
    const next = bmsRoots.filter((p) => p !== path);
    setBmsRoots(next);
    refreshSongStats(next);
  };

  const addTableUrl = (url?: string) => {
    const target = (url ?? newUrl).trim();
    if (!target || tables.includes(target)) return;
    const next = [...tables, target];
    setTables(next);
    if (!url) setNewUrl("");
    refreshTableInfos(next, tableDir);
  };

  const removeTable = (url: string) => {
    const next = tables.filter((u) => u !== url);
    setTables(next);
    setTableInfos((prev) => prev.filter((item) => item.url !== url));
  };

  const saveAll = async () => {
    setSaving(true);
    try {
      await api.saveSysConfig(instance.gameDir, {
        bmsroot: bmsRoots,
        tableURL: tables,
      });
      notify(t.app.saved);
    } catch (e) {
      notify(String(e), true);
    } finally {
      setSaving(false);
    }
  };

  // === Table Actions ===
  const handleCheckUpdates = async () => {
    if (tables.length === 0) return;
    setCheckingTables(true);
    try {
      const results = await api.checkTableUpdates(instance.gameDir, tables, tableDir);
      const nextMap: Record<string, TableUpdateCheckResult> = {};
      for (const r of results) {
        nextMap[r.url] = r;
      }
      setCheckMap(nextMap);
      const updCount = results.filter((r) => r.status === "update_available").length;
      const missingCount = results.filter((r) => r.status === "not_loaded").length;
      const errCount = results.filter((r) => r.status === "error").length;
      const parts = [
        `${updCount} ${t.library.tableHasUpdate}`,
        `${missingCount} ${t.library.tableNotLoaded}`,
      ];
      if (errCount > 0) parts.push(`${errCount} ${t.library.tablesFailedSummary}`);
      notify(`${t.library.checkUpdates}: ${parts.join(", ")}`, errCount > 0 && updCount === 0 && missingCount === 0);
    } catch (e) {
      notify(String(e), true);
    } finally {
      setCheckingTables(false);
    }
  };

  const handleUpdateTables = async (urlsToUpdate: string[], newOnly = false) => {
    if (urlsToUpdate.length === 0) return;
    setUpdatingTables(true);
    if (urlsToUpdate.length === 1) setUpdatingSingleUrl(urlsToUpdate[0]);
    try {
      const batch = await api.updateTables(instance.id, urlsToUpdate, newOnly, tableDir);
      await refreshTableInfos(tables, tableDir);
      // Update per-URL status cleanly: succeeded -> up_to_date, failed -> keep error & header title/symbol!
      setCheckMap((prev) => {
        const next = { ...prev };
        for (const r of batch.results) {
          const prevEntry = prev[r.url];
          if (r.status === "updated") {
            next[r.url] = {
              url: r.url,
              status: "up_to_date",
              remoteName: r.name ?? prevEntry?.remoteName ?? null,
              remoteSymbol: r.symbol ?? prevEntry?.remoteSymbol ?? null,
              remoteSongCount: r.songCount,
              localSongCount: r.songCount,
              delta: 0,
              message: null,
            };
          } else if (r.status === "error") {
            next[r.url] = {
              url: r.url,
              status: "error",
              remoteName: r.name ?? prevEntry?.remoteName ?? null,
              remoteSymbol: r.symbol ?? prevEntry?.remoteSymbol ?? null,
              remoteSongCount: null,
              localSongCount: prevEntry?.localSongCount ?? 0,
              delta: 0,
              message: r.message ?? t.library.tableCheckError,
            };
          }
        }
        return next;
      });
      if (batch.failed > 0) {
        const firstErr = batch.results.find((r) => r.status === "error")?.message;
        const summary =
          batch.updated > 0
            ? `${t.library.tablesUpdatedSummary}: ${batch.updated}, ${t.library.tablesFailedSummary}: ${batch.failed}`
            : `${t.library.tablesFailedSummary}: ${batch.failed}${firstErr ? ` (${firstErr})` : ""}`;
        notify(summary, true);
      } else {
        notify(`${t.library.tablesUpdatedSummary}: ${batch.updated}`);
      }
    } catch (e) {
      notify(String(e), true);
    } finally {
      setUpdatingTables(false);
      setUpdatingSingleUrl(null);
    }
  };

  // === SongDB & Everything Actions ===
  const handleToggleBundledEverything = async () => {
    if (!evStatus) return;
    try {
      if (evStatus.mode === "bundled_running") {
        const st = await api.stopBundledEverything();
        setEvStatus(st);
      } else {
        const st = await api.startBundledEverything(bmsRoots);
        setEvStatus(st);
        notify(st.detail);
      }
    } catch (e) {
      notify(String(e), true);
    }
  };

  const handleScanSongs = async (mode: "turbo" | "full", targetRoot?: string) => {
    setScanningSongs(true);
    try {
      const summary = await api.scanSongLibrary(instance.id, bmsRoots, mode, targetRoot);
      notify(summary.message);
      await refreshSongStats(bmsRoots);
    } catch (e) {
      notify(String(e), true);
    } finally {
      setScanningSongs(false);
    }
  };

  const handleImportPack = async () => {
    const dest = packTargetRoot || bmsRoots[0];
    if (!dest) {
      notify(t.library.addFolder, true);
      return;
    }
    const selected = await openDialog({
      multiple: false,
      filters: [{ name: "BMS Song Pack (ZIP)", extensions: ["zip"] }],
    });
    if (typeof selected !== "string") return;
    setImportingPack(true);
    try {
      const summary = await api.importSongPack(instance.id, bmsRoots, selected, dest);
      notify(summary.message);
      await refreshSongStats(bmsRoots);
    } catch (e) {
      notify(String(e), true);
    } finally {
      setImportingPack(false);
    }
  };

  const loadedCount = useMemo(
    () => tableInfos.filter((x) => x.loaded).length,
    [tableInfos]
  );
  const missingUrls = useMemo(
    () => tableInfos.filter((x) => !x.loaded).map((x) => x.url),
    [tableInfos]
  );
  const updatableUrls = useMemo(
    () =>
      Object.values(checkMap)
        .filter((c) => c.status === "update_available")
        .map((c) => c.url),
    [checkMap]
  );

  const filteredTableInfos = useMemo(() => {
    const q = search.trim().toLowerCase();
    return tableInfos.filter((item) => {
      const chk = checkMap[item.url];
      if (tableFilter === "missing" && item.loaded) return false;
      if (tableFilter === "updates" && chk?.status !== "update_available") return false;
      if (!q) return true;
      return (
        item.name.toLowerCase().includes(q) ||
        item.symbol.toLowerCase().includes(q) ||
        item.url.toLowerCase().includes(q) ||
        (chk?.remoteName?.toLowerCase().includes(q) ?? false)
      );
    });
  }, [tableInfos, checkMap, tableFilter, search]);

  const everythingBadgeInfo = () => {
    if (!evStatus) return { tone: "neutral" as const, text: "..." };
    switch (evStatus.mode) {
      case "system":
        return { tone: "success" as const, text: t.library.everythingSystem };
      case "bundled_running":
        return { tone: "success" as const, text: t.library.everythingBundledOn };
      case "bundled_stopped":
        return { tone: "accent" as const, text: t.library.everythingBundledOff };
      case "es_cli":
        return { tone: "success" as const, text: t.library.everythingEs };
      default:
        return { tone: "neutral" as const, text: t.library.everythingFallback };
    }
  };

  const evBadge = everythingBadgeInfo();
  const rootStatMap = useMemo(() => {
    const m: Record<string, { exists: boolean; songCount: number }> = {};
    for (const r of dbStats?.rootStats || []) {
      m[r.path] = { exists: r.exists, songCount: r.songCount };
    }
    return m;
  }, [dbStats]);

  return (
    <div className="h-full overflow-y-auto">
      <div className="max-w-[1000px] mx-auto px-6 py-5 space-y-5">
        <PageHeader
          title={t.library.title}
          subtitle={t.library.subtitle}
          actions={
            <button
              onClick={saveAll}
              disabled={saving}
              className="fluent-btn-primary h-9 px-4 rounded-[7px] text-[13px] font-medium flex items-center gap-1.5 disabled:opacity-40"
            >
              <Save className="w-4 h-4" />
              {t.library.saveLibrary}
            </button>
          }
        />

        {/* Segmented Sub-Tab Switcher */}
        <div className="inline-flex p-1 rounded-[9px] bg-[var(--bg-sidebar)] border border-[var(--border-subtle)] gap-0.5">
          <button
            onClick={() => setSubTab("songs")}
            className={`px-4 py-1.5 rounded-[7px] text-[12px] font-medium flex items-center gap-1.5 transition ${
              subTab === "songs"
                ? "bg-[var(--bg-surface)] text-[var(--text-primary)] shadow-[var(--shadow-nav-active)]"
                : "text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
            }`}
          >
            <Database
              className={`w-3.5 h-3.5 ${
                subTab === "songs" ? "text-[var(--accent)]" : "text-[var(--text-tertiary)]"
              }`}
            />
            {t.library.tabSongs}
            {dbStats && (
              <span className="text-[11px] text-[var(--text-tertiary)] tabular-nums">
                ({dbStats.totalSongs.toLocaleString()})
              </span>
            )}
          </button>

          <button
            onClick={() => setSubTab("tables")}
            className={`px-4 py-1.5 rounded-[7px] text-[12px] font-medium flex items-center gap-1.5 transition ${
              subTab === "tables"
                ? "bg-[var(--bg-surface)] text-[var(--text-primary)] shadow-[var(--shadow-nav-active)]"
                : "text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
            }`}
          >
            <Table2
              className={`w-3.5 h-3.5 ${
                subTab === "tables" ? "text-[var(--accent)]" : "text-[var(--text-tertiary)]"
              }`}
            />
            {t.library.tabTables}
            <span className="text-[11px] text-[var(--text-tertiary)] tabular-nums">
              ({loadedCount}/{tables.length})
            </span>
          </button>
        </div>

        {/* ===================== TAB 1: SONG LIBRARY & PACK LOADER ===================== */}
        {subTab === "songs" && (
          <div className="space-y-5">
            {/* Turbo Scan & Everything Engine Hero Card */}
            <section className="surface-card p-5 space-y-4">
              <div className="flex flex-wrap items-center justify-between gap-4">
                <div className="flex flex-wrap items-center gap-6">
                  <div>
                    <div className="text-[11px] text-[var(--text-tertiary)]">
                      {t.library.totalSongs}
                    </div>
                    <div className="text-[22px] font-semibold text-[var(--text-primary)] tabular-nums leading-tight">
                      {dbStats ? dbStats.totalSongs.toLocaleString() : "—"}
                    </div>
                  </div>
                  <div className="h-8 w-px bg-[var(--border-subtle)]" />
                  <div>
                    <div className="text-[11px] text-[var(--text-tertiary)]">
                      {t.library.totalFolders}
                    </div>
                    <div className="text-[18px] font-semibold text-[var(--text-primary)] tabular-nums leading-tight">
                      {dbStats ? dbStats.totalFolders.toLocaleString() : "—"}
                    </div>
                  </div>
                  <div className="h-8 w-px bg-[var(--border-subtle)]" />
                  <div>
                    <div className="text-[11px] text-[var(--text-tertiary)]">
                      {t.library.dbSize}
                    </div>
                    <div className="text-[15px] font-medium text-[var(--text-secondary)] tabular-nums leading-tight mt-0.5">
                      {dbStats
                        ? `${(dbStats.dbSizeBytes / 1024 / 1024).toFixed(1)} MB`
                        : "—"}
                    </div>
                  </div>
                </div>

                <div className="flex flex-wrap items-center gap-2">
                  <button
                    onClick={() => handleScanSongs("full")}
                    disabled={scanningSongs || importingPack}
                    className="fluent-btn-secondary h-9 px-3.5 rounded-[7px] text-[12px] font-medium flex items-center gap-1.5 disabled:opacity-40"
                  >
                    <RefreshCw className="w-3.5 h-3.5" />
                    {t.library.fullScan}
                  </button>
                  <button
                    onClick={() => handleScanSongs("turbo")}
                    disabled={scanningSongs || importingPack}
                    title={t.library.turboScanHint}
                    className="fluent-btn-primary h-9 px-4 rounded-[7px] text-[13px] font-semibold flex items-center gap-1.5 disabled:opacity-40"
                  >
                    {scanningSongs ? (
                      <Loader2 className="w-4 h-4 animate-spin" />
                    ) : (
                      <Zap className="w-4 h-4" />
                    )}
                    {t.library.turboScan}
                  </button>
                </div>
              </div>

              {/* Acceleration Engine & Pack Import bar */}
              <div className="pt-3.5 border-t border-[var(--border-subtle)] flex flex-wrap items-center justify-between gap-3">
                <div className="flex flex-wrap items-center gap-2">
                  <Badge tone={evBadge.tone}>
                    <Zap className="w-3 h-3" />
                    {evBadge.text}
                  </Badge>
                  {evStatus?.bundledAvailable &&
                    evStatus.mode !== "system" && (
                      <button
                        onClick={handleToggleBundledEverything}
                        className="fluent-btn-secondary h-7 px-2.5 rounded-[6px] text-[11px] font-medium flex items-center gap-1"
                      >
                        <Power className="w-3 h-3" />
                        {evStatus.mode === "bundled_running"
                          ? t.library.stopEverything
                          : t.library.startEverything}
                      </button>
                    )}
                </div>

                {/* One-click ZIP Pack Importer */}
                <div className="flex items-center gap-1.5">
                  <span className="text-[11px] text-[var(--text-tertiary)]">
                    {t.library.importPackTarget}:
                  </span>
                  <select
                    value={packTargetRoot}
                    onChange={(e) => setPackTargetRoot(e.target.value)}
                    className="fluent-input h-7 px-2 text-[11px] font-mono max-w-[200px]"
                  >
                    {bmsRoots.map((r) => (
                      <option key={r} value={r}>
                        {r}
                      </option>
                    ))}
                  </select>
                  <button
                    onClick={handleImportPack}
                    disabled={importingPack || scanningSongs || bmsRoots.length === 0}
                    className="fluent-btn-secondary h-7 px-3 rounded-[6px] text-[12px] font-medium flex items-center gap-1.5 disabled:opacity-40"
                  >
                    {importingPack ? (
                      <Loader2 className="w-3.5 h-3.5 animate-spin" />
                    ) : (
                      <PackagePlus className="w-3.5 h-3.5 text-[var(--accent)]" />
                    )}
                    {t.library.importPack}
                  </button>
                </div>
              </div>

              {/* Live Scan Progress Bar */}
              {scanProgress && (
                <div
                  className={`rounded-[8px] border px-3.5 py-2.5 text-[12px] space-y-1.5 ${
                    scanProgress.running
                      ? "bg-[var(--accent-soft)] border-[var(--accent-border)] text-[var(--accent-text)]"
                      : "bg-[var(--success-bg)] border-[var(--success-border)] text-[var(--success-text)]"
                  }`}
                >
                  <div className="flex items-center justify-between gap-2 font-medium">
                    <span className="truncate">{scanProgress.message}</span>
                    <span className="font-mono text-[11px] tabular-nums shrink-0">
                      {(scanProgress.elapsedMs / 1000).toFixed(2)}s
                    </span>
                  </div>
                  {scanProgress.running && scanProgress.changedFolders > 0 && (
                    <div className="h-1.5 rounded-full bg-black/10 overflow-hidden">
                      <div
                        className="h-full bg-[var(--accent)] transition-all duration-200"
                        style={{
                          width: `${Math.min(
                            100,
                            Math.round(
                              (scanProgress.processedFolders /
                                Math.max(1, scanProgress.changedFolders)) *
                                100
                            )
                          )}%`,
                        }}
                      />
                    </div>
                  )}
                </div>
              )}
            </section>

            {/* BMS Root Folders List */}
            <section>
              <SectionTitle
                right={
                  <button
                    onClick={addRootFolder}
                    className="fluent-btn-secondary h-7 px-2.5 rounded-[6px] text-[12px] font-medium flex items-center gap-1.5"
                  >
                    <FolderPlus className="w-3.5 h-3.5 text-[var(--accent)]" />
                    {t.library.addFolder}
                  </button>
                }
              >
                {t.library.bmsRootTitle} ({bmsRoots.length})
              </SectionTitle>

              <div className="surface-card overflow-hidden">
                <div className="divide-y divide-[var(--border-subtle)]">
                  {bmsRoots.map((root) => {
                    const info = rootStatMap[root];
                    const ok = info ? info.exists : true;
                    const count = info?.songCount ?? 0;
                    return (
                      <div
                        key={root}
                        className="px-4 py-3 flex items-center justify-between gap-3 hover:bg-[var(--bg-surface-subtle)]/60 transition-colors"
                      >
                        <div className="flex items-center gap-3 min-w-0">
                          <div className="w-8 h-8 rounded-lg bg-[var(--bg-surface-subtle)] border border-[var(--border-subtle)] flex items-center justify-center shrink-0">
                            {ok ? (
                              <FolderOpen className="w-4 h-4 text-[var(--accent)]" />
                            ) : (
                              <XCircle className="w-4 h-4 text-[var(--danger-text)]" />
                            )}
                          </div>
                          <div className="min-w-0">
                            <div className="text-[12px] font-mono font-medium text-[var(--text-primary)] truncate">
                              {root}
                            </div>
                            <div className="flex items-center gap-2 mt-0.5">
                              <Badge tone={ok ? "success" : "danger"}>
                                {ok ? t.library.pathValid : t.library.pathMissing}
                              </Badge>
                              <span className="text-[11px] text-[var(--text-tertiary)] tabular-nums">
                                {count.toLocaleString()} {t.library.songsUnit}
                              </span>
                            </div>
                          </div>
                        </div>

                        <div className="flex items-center gap-1.5 shrink-0">
                          <button
                            onClick={() => handleScanSongs("turbo", root)}
                            disabled={!ok || scanningSongs}
                            title={t.library.refreshRoot}
                            className="fluent-btn-secondary h-7 px-2.5 rounded-[6px] text-[11px] font-medium flex items-center gap-1 disabled:opacity-40"
                          >
                            <Zap className="w-3 h-3 text-[var(--accent)]" />
                            {t.library.refreshRoot}
                          </button>
                          <button
                            onClick={() => removeRoot(root)}
                            className="p-1.5 rounded-md text-[var(--text-tertiary)] hover:text-[var(--danger-text)] hover:bg-[var(--danger-bg)] transition"
                          >
                            <Trash2 className="w-3.5 h-3.5" />
                          </button>
                        </div>
                      </div>
                    );
                  })}
                </div>
              </div>
            </section>
          </div>
        )}

        {/* ===================== TAB 2: DIFFICULTY TABLES ===================== */}
        {subTab === "tables" && (
          <div className="space-y-4">
            {/* Table Action Bar */}
            <section className="surface-card p-4 space-y-3.5">
              <div className="flex flex-wrap items-center justify-between gap-3">
                <div className="flex flex-wrap items-center gap-2">
                  <button
                    onClick={handleCheckUpdates}
                    disabled={checkingTables || updatingTables || tables.length === 0}
                    className="fluent-btn-secondary h-8 px-3 rounded-[6px] text-[12px] font-medium flex items-center gap-1.5 disabled:opacity-40"
                  >
                    {checkingTables ? (
                      <Loader2 className="w-3.5 h-3.5 animate-spin text-[var(--accent)]" />
                    ) : (
                      <Sparkles className="w-3.5 h-3.5 text-[var(--accent)]" />
                    )}
                    {checkingTables ? t.library.checking : t.library.checkUpdates}
                  </button>

                  {missingUrls.length > 0 && (
                    <button
                      onClick={() => handleUpdateTables(missingUrls, true)}
                      disabled={updatingTables}
                      className="fluent-btn-secondary h-8 px-3 rounded-[6px] text-[12px] font-medium flex items-center gap-1.5 disabled:opacity-40"
                    >
                      <DownloadCloud className="w-3.5 h-3.5 text-[var(--accent)]" />
                      {t.library.loadMissing} ({missingUrls.length})
                    </button>
                  )}

                  {updatableUrls.length > 0 && (
                    <button
                      onClick={() => handleUpdateTables(updatableUrls, false)}
                      disabled={updatingTables}
                      className="fluent-btn-primary h-8 px-3 rounded-[6px] text-[12px] font-medium flex items-center gap-1.5 disabled:opacity-40"
                    >
                      <RefreshCw className="w-3.5 h-3.5" />
                      {t.library.tableHasUpdate} ({updatableUrls.length})
                    </button>
                  )}

                  <button
                    onClick={() => handleUpdateTables(tables, false)}
                    disabled={updatingTables || tables.length === 0}
                    className="fluent-btn-secondary h-8 px-3 rounded-[6px] text-[12px] font-medium flex items-center gap-1.5 disabled:opacity-40"
                  >
                    {updatingTables ? (
                      <Loader2 className="w-3.5 h-3.5 animate-spin" />
                    ) : (
                      <RefreshCw className="w-3.5 h-3.5" />
                    )}
                    {updatingTables ? t.library.updatingTables : t.library.updateAllTables}
                  </button>
                </div>

                {/* Filter + Search */}
                <div className="table-filters flex flex-wrap items-center gap-2">
                  <div className="inline-flex p-0.5 rounded-[7px] bg-[var(--bg-sidebar)] border border-[var(--border-subtle)] text-[11px]">
                    {(
                      [
                        ["all", `${t.library.filterAll} (${tables.length})`],
                        ["missing", `${t.library.filterMissing} (${missingUrls.length})`],
                        ["updates", `${t.library.filterUpdates} (${updatableUrls.length})`],
                      ] as const
                    ).map(([id, label]) => (
                      <button
                        key={id}
                        onClick={() => setTableFilter(id)}
                        className={`px-2 py-1 rounded-[5px] font-medium transition ${
                          tableFilter === id
                            ? "bg-[var(--bg-surface)] text-[var(--text-primary)] shadow-xs"
                            : "text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                        }`}
                      >
                        {label}
                      </button>
                    ))}
                  </div>

                  <div className="relative w-56">
                    <Search className="w-3.5 h-3.5 text-[var(--text-tertiary)] absolute left-2.5 top-1/2 -translate-y-1/2" />
                    <input
                      value={search}
                      onChange={(e) => setSearch(e.target.value)}
                      aria-label={t.library.searchTable}
                        placeholder={t.library.searchTable}
                      className="fluent-input w-full h-8 pl-8 pr-2.5 text-[12px]"
                    />
                  </div>
                </div>
              </div>

              {/* Live table update progress */}
              {tableProgress && tableProgress.running && (
                <div className="rounded-[7px] bg-[var(--accent-soft)] border border-[var(--accent-border)] px-3 py-2 text-[12px] text-[var(--accent-text)] space-y-1.5">
                  <div className="flex items-center justify-between gap-2">
                    <span className="truncate font-medium font-mono">
                      [{tableProgress.current}/{tableProgress.total}] {tableProgress.message}
                    </span>
                    <span className="tabular-nums shrink-0">
                      {Math.round(
                        (tableProgress.current / Math.max(1, tableProgress.total)) * 100
                      )}
                      %
                    </span>
                  </div>
                  <div className="h-1.5 rounded-full bg-black/10 overflow-hidden">
                    <div
                      className="h-full bg-[var(--accent)] transition-all duration-150"
                      style={{
                        width: `${Math.round(
                          (tableProgress.current / Math.max(1, tableProgress.total)) * 100
                        )}%`,
                      }}
                    />
                  </div>
                </div>
              )}

              {/* Add URL & Community Presets */}
              <div className="pt-3 border-t border-[var(--border-subtle)] space-y-3">
                <div className="flex gap-2">
                  <input
                    value={newUrl}
                    onChange={(e) => setNewUrl(e.target.value)}
                    onKeyDown={(e) => e.key === "Enter" && addTableUrl()}
                    placeholder={t.library.addTablePlaceholder}
                    className="fluent-input flex-1 h-8 px-3 text-[12px] font-mono"
                  />
                  <button
                    onClick={() => addTableUrl()}
                    className="fluent-btn-primary h-8 px-3.5 rounded-[6px] text-[12px] font-medium flex items-center gap-1"
                  >
                    <Plus className="w-3.5 h-3.5" />
                    {t.library.addTableBtn}
                  </button>
                </div>

                <div>
                  <div className="text-[11px] font-medium text-[var(--text-tertiary)] mb-1.5">
                    {t.library.popularPresets}
                  </div>
                  <div className="flex flex-wrap gap-1.5">
                    {POPULAR_TABLES.map((pt) => {
                      const added = tables.includes(pt.url);
                      return (
                        <button
                          key={pt.url}
                          disabled={added}
                          onClick={() => addTableUrl(pt.url)}
                          className={`px-2.5 py-1 rounded-[6px] text-[12px] border transition flex items-center gap-1.5 ${
                            added
                              ? "bg-[var(--success-bg)] border-[var(--success-border)] text-[var(--success-text)] cursor-default"
                              : "bg-[var(--bg-surface-subtle)] border-[var(--border-subtle)] text-[var(--text-primary)] hover:border-[var(--accent)] hover:text-[var(--accent-text)]"
                          }`}
                        >
                          <span className="text-[10px] font-mono opacity-65">
                            {pt.tag}
                          </span>
                          <span>{pt.label}</span>
                          {added && <span className="text-[10px] font-bold">✓</span>}
                        </button>
                      );
                    })}
                  </div>
                </div>
              </div>
            </section>

            {/* Rich Difficulty Table Rows */}
            <div className="surface-card overflow-hidden">
              <div className="divide-y divide-[var(--border-subtle)]">
                {filteredTableInfos.map((item) => {
                  const chk = checkMap[item.url];
                  const displayName = chk?.remoteName || item.name;
                  const displaySymbol = item.symbol || chk?.remoteSymbol || "";
                  const isRefreshingThis = updatingSingleUrl === item.url;
                  return (
                    <div
                      key={item.url}
                      className="px-4 py-3 flex items-center justify-between gap-4 hover:bg-[var(--bg-surface-subtle)]/60 transition-colors"
                    >
                      <div className="flex items-center gap-3 min-w-0">
                        {/* Symbol Pill */}
                        <div
                          className={`min-w-[38px] h-9 px-2 rounded-[8px] border flex items-center justify-center text-[12px] font-bold shrink-0 ${
                            item.loaded
                              ? "bg-[var(--accent-soft)] border-[var(--accent-border)] text-[var(--accent-text)]"
                              : "bg-[var(--bg-surface-subtle)] border-[var(--border-subtle)] text-[var(--text-tertiary)]"
                          }`}
                        >
                          {displaySymbol || "—"}
                        </div>

                        <div className="min-w-0">
                          <div className="flex items-center gap-2 flex-wrap">
                            <span className="text-[13px] font-semibold text-[var(--text-primary)] truncate">
                              {displayName}
                            </span>

                            {/* Loaded / Missing Badge */}
                            <Badge tone={item.loaded ? "success" : "warn"}>
                              {item.loaded ? t.library.tableLoaded : t.library.tableNotLoaded}
                            </Badge>

                            {/* Remote Check Result Badge */}
                            {chk?.status === "update_available" && (
                              <Badge tone="accent">
                                {t.library.tableHasUpdate}
                                {chk.delta !== 0
                                  ? ` ${chk.delta > 0 ? `+${chk.delta}` : chk.delta}`
                                  : ""}
                              </Badge>
                            )}
                            {chk?.status === "up_to_date" && (
                              <Badge tone="neutral">
                                <CheckCircle2 className="w-3 h-3 text-[var(--success-text)]" />
                                {t.library.tableUpToDate}
                              </Badge>
                            )}
                            {chk?.status === "error" && (
                              <Badge tone="danger" title={chk.message ?? undefined}>
                                {t.library.tableCheckError}
                              </Badge>
                            )}
                          </div>

                          <div className="flex flex-wrap items-center gap-x-2.5 gap-y-0.5 text-[11px] text-[var(--text-tertiary)] mt-0.5 tabular-nums">
                            {item.loaded && (
                              <>
                                <span className="text-[var(--text-secondary)] font-medium">
                                  {item.songCount.toLocaleString()} {t.library.songsUnit}
                                </span>
                                <span>
                                  {item.folderCount} {t.library.levelsUnit}
                                </span>
                                {item.courseCount > 0 && (
                                  <span>
                                    {item.courseCount} {t.library.coursesUnit}
                                  </span>
                                )}
                                {item.updatedAt && <span>· {item.updatedAt}</span>}
                                <span>·</span>
                              </>
                            )}
                            <span className="font-mono truncate max-w-[420px]">
                              {item.url}
                            </span>
                          </div>
                          {chk?.status === "error" && chk.message && (
                            <div className="text-[11px] text-[var(--danger-text)] mt-0.5 break-words">
                              {chk.message}
                            </div>
                          )}
                        </div>
                      </div>

                      <div className="flex items-center gap-1 shrink-0">
                        <button
                          onClick={() => handleUpdateTables([item.url], false)}
                          disabled={updatingTables}
                          title={t.library.refreshOneTable}
                          className="fluent-btn-secondary w-7 h-7 rounded-[6px] flex items-center justify-center text-[var(--text-secondary)] disabled:opacity-40"
                        >
                          <RefreshCw
                            className={`w-3.5 h-3.5 ${
                              isRefreshingThis ? "animate-spin text-[var(--accent)]" : ""
                            }`}
                          />
                        </button>
                        <button
                          onClick={() => openUrl(item.url)}
                          title={t.library.openUrl}
                          className="fluent-btn-secondary w-7 h-7 rounded-[6px] flex items-center justify-center text-[var(--text-secondary)]"
                        >
                          <ExternalLink className="w-3.5 h-3.5" />
                        </button>
                        <button
                          onClick={() => removeTable(item.url)}
                          className="p-1.5 rounded-md text-[var(--text-tertiary)] hover:text-[var(--danger-text)] hover:bg-[var(--danger-bg)] transition"
                        >
                          <Trash2 className="w-3.5 h-3.5" />
                        </button>
                      </div>
                    </div>
                  );
                })}
              </div>
            </div>
          </div>
        )}
      </div>
    </div>
  );
};
