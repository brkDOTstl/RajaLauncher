import React, { useEffect, useMemo, useRef, useState } from "react";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import {
  AlertTriangle,
  AppWindow,
  DownloadCloud,
  Globe,
  Loader2,
  Plus,
  Puzzle,
  RefreshCw,
  ShieldCheck,
  TerminalSquare,
  Trash2,
} from "lucide-react";
import { api } from "../api";
import {
  Badge,
  ExpanderCard,
  PageHeader,
  SectionTitle,
  ToggleSwitch,
} from "../components/ui";
import type { Translations } from "../i18n";
import type {
  GameInstance,
  Language,
  ModAgentConfig,
  ModFeedEntryView,
  ModFeedSource,
  PluginUiDescriptor,
} from "../types";

interface Props {
  t: Translations;
  language: Language;
  instance: GameInstance;
  gameRunning: boolean;
  pluginUis: PluginUiDescriptor[];
  onOpenPluginUi: (modId: string) => void;
  onUpdateInstance: (next: GameInstance) => Promise<void>;
  onRescan: () => Promise<void>;
  notify: (msg: string, isError?: boolean) => void;
}

function localized(map: Record<string, string> | undefined, lang: Language, fallback: string): string {
  if (!map) return fallback;
  return map[lang] || map.en || map.zh || map.ja || Object.values(map)[0] || fallback;
}

function loadKindBadge(kind?: string): string {
  if (kind === "host-mod-spi") return "SPI";
  if (kind === "ir-plugin") return "IR";
  return "Agent";
}

export const ModsView: React.FC<Props> = ({
  t,
  language,
  instance,
  gameRunning,
  pluginUis,
  onOpenPluginUi,
  onUpdateInstance,
  onRescan,
  notify,
}) => {
  const [section, setSection] = useState<"installed" | "updates">("installed");
  const [expandedId, setExpandedId] = useState<string | null>(null);

  const [feeds, setFeeds] = useState<ModFeedSource[]>([]);
  const [entries, setEntries] = useState<ModFeedEntryView[]>([]);
  const [feedErrors, setFeedErrors] = useState<string[]>([]);
  const [checkedOnce, setCheckedOnce] = useState(false);
  const [checking, setChecking] = useState(false);
  const [installingKey, setInstallingKey] = useState<string | null>(null);
  const [newFeedUrl, setNewFeedUrl] = useState("");
  const [newFeedName, setNewFeedName] = useState("");

  const activeInstanceIdRef = useRef(instance.id);
  const checkSeqRef = useRef(0);
  const feedSeqRef = useRef(0);
  const installInFlightRef = useRef(false);
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  useEffect(() => {
    activeInstanceIdRef.current = instance.id;
    checkSeqRef.current += 1;
    installInFlightRef.current = false;
    setEntries([]);
    setFeedErrors([]);
    setCheckedOnce(false);
    setChecking(false);
    setInstallingKey(null);
  }, [instance.id]);

  useEffect(() => {
    const fSeq = ++feedSeqRef.current;
    api
      .listModFeeds()
      .then((list) => {
        if (mountedRef.current && fSeq === feedSeqRef.current) {
          setFeeds(list);
        }
      })
      .catch(() => {});
  }, []);

  const enabledFeedIds = useMemo(() => {
    const s = new Set<string>();
    for (const f of feeds) {
      if (f.enabled) s.add(f.id);
    }
    return s;
  }, [feeds]);

  const visibleEntries = useMemo(
    () =>
      entries.filter(
        (item) =>
          item.instanceId === instance.id &&
          (feeds.length === 0 || enabledFeedIds.has(item.feedId))
      ),
    [entries, instance.id, feeds.length, enabledFeedIds]
  );

  const pluginUiByModId = useMemo(() => {
    const map = new Map<string, PluginUiDescriptor>();
    for (const p of pluginUis) {
      map.set(p.modId, p);
    }
    return map;
  }, [pluginUis]);

  const toggleMod = async (mod: ModAgentConfig) => {
    if (mod.loadKind === "host-mod-spi") {
      if (gameRunning) {
        notify(t.mods.stopGameFirst, true);
        return;
      }
      try {
        const updated = await api.setSpiModEnabled(instance.id, mod.id, !mod.enabled);
        await onUpdateInstance(updated);
      } catch (e) {
        notify(String(e), true);
      }
      return;
    }
    const mods = instance.mods.map((m) =>
      m.id === mod.id ? { ...m, enabled: !m.enabled } : m
    );
    await onUpdateInstance({ ...instance, mods });
  };

  const updateMod = async (id: string, patch: Partial<ModAgentConfig>) => {
    const mods = instance.mods.map((m) => (m.id === id ? { ...m, ...patch } : m));
    await onUpdateInstance({ ...instance, mods });
  };

  const removeMod = async (id: string) => {
    const mods = instance.mods.filter((m) => m.id !== id);
    await onUpdateInstance({ ...instance, mods });
  };

  const addExternalMod = async () => {
    try {
      const selected = await openDialog({
        multiple: false,
        filters: [{ name: "JavaAgent JAR", extensions: ["jar"] }],
      });
      if (typeof selected !== "string") return;
      const mod = await api.inspectModJar(selected, instance.gameDir);
      await onUpdateInstance({
        ...instance,
        mods: [...instance.mods, mod],
      });
      setExpandedId(mod.id);
      notify(`${t.app.saved}: ${mod.name}`);
    } catch (e) {
      notify(String(e), true);
    }
  };

  const handleCheckUpdates = async () => {
    const reqInstanceId = instance.id;
    const seq = ++checkSeqRef.current;
    const fSeq = feedSeqRef.current;
    setChecking(true);
    try {
      const res = await api.checkModUpdates(reqInstanceId);
      if (
        !mountedRef.current ||
        seq !== checkSeqRef.current ||
        fSeq !== feedSeqRef.current ||
        activeInstanceIdRef.current !== reqInstanceId
      ) {
        return;
      }
      const enabledIds = new Set(res.feeds.filter((f) => f.enabled).map((f) => f.id));
      setFeeds(res.feeds);
      setEntries(
        res.entries.filter(
          (item) =>
            item.instanceId === reqInstanceId && enabledIds.has(item.feedId)
        )
      );
      setFeedErrors(res.errors);
      setCheckedOnce(true);
    } catch (e) {
      if (
        mountedRef.current &&
        seq === checkSeqRef.current &&
        fSeq === feedSeqRef.current &&
        activeInstanceIdRef.current === reqInstanceId
      ) {
        notify(String(e), true);
      }
    } finally {
      if (
        mountedRef.current &&
        seq === checkSeqRef.current &&
        fSeq === feedSeqRef.current &&
        activeInstanceIdRef.current === reqInstanceId
      ) {
        setChecking(false);
      }
    }
  };

  const invalidatePendingFeedChecks = () => {
    feedSeqRef.current += 1;
    checkSeqRef.current += 1;
    setChecking(false);
  };

  const handleAddFeed = async () => {
    const url = newFeedUrl.trim();
    if (!url) return;
    try {
      const next = await api.addModFeed(url, newFeedName.trim() || undefined);
      if (!mountedRef.current) return;
      invalidatePendingFeedChecks();
      setFeeds(next);
      setNewFeedUrl("");
      setNewFeedName("");
      notify(t.mods.sourceAdded);
    } catch (e) {
      notify(String(e), true);
    }
  };

  const handleToggleFeed = async (feed: ModFeedSource) => {
    if (feed.trust === "official") return;
    const nextEnabled = !feed.enabled;
    try {
      const next = await api.toggleModFeed(feed.id, nextEnabled);
      if (!mountedRef.current) return;
      invalidatePendingFeedChecks();
      setFeeds(next);
      if (!nextEnabled) {
        setEntries((prev) => prev.filter((e) => e.feedId !== feed.id));
      }
    } catch (e) {
      notify(String(e), true);
    }
  };

  const handleRemoveFeed = async (feedId: string) => {
    try {
      const next = await api.removeModFeed(feedId);
      if (!mountedRef.current) return;
      invalidatePendingFeedChecks();
      setFeeds(next);
      setEntries((prev) => prev.filter((e) => e.feedId !== feedId));
      notify(t.mods.sourceRemoved);
    } catch (e) {
      notify(String(e), true);
    }
  };

  const handleInstallEntry = async (item: ModFeedEntryView) => {
    const reqInstanceId = instance.id;
    if (item.instanceId !== reqInstanceId) {
      return;
    }
    if (feeds.length > 0 && !enabledFeedIds.has(item.feedId)) {
      return;
    }
    if (gameRunning) {
      notify(t.mods.stopGameFirst, true);
      return;
    }
    if (installInFlightRef.current || installingKey !== null) {
      return;
    }
    installInFlightRef.current = true;
    const key = `${item.feedId}::${item.entry.id}`;
    setInstallingKey(key);
    try {
      const res = await api.installModFromFeed(reqInstanceId, item.feedId, item.entry.id);
      if (!mountedRef.current || activeInstanceIdRef.current !== reqInstanceId) {
        return;
      }
      notify(`${t.mods.installedOk}: ${res.modId} v${res.version}`);
      await onRescan();
      if (mountedRef.current && activeInstanceIdRef.current === reqInstanceId) {
        await handleCheckUpdates();
      }
    } catch (e) {
      if (mountedRef.current && activeInstanceIdRef.current === reqInstanceId) {
        notify(String(e), true);
      }
    } finally {
      installInFlightRef.current = false;
      if (mountedRef.current && activeInstanceIdRef.current === reqInstanceId) {
        setInstallingKey(null);
      }
    }
  };

  const enabledCount = instance.mods.filter((m) => m.enabled).length;

  return (
    <div className="h-full overflow-y-auto">
      <div className="max-w-[960px] mx-auto px-6 py-5 space-y-5">
        <PageHeader
          title={t.mods.title}
          subtitle={t.mods.subtitle}
          actions={
            <>
              <Badge tone="accent" className="h-8 px-2.5 text-[12px] tabular-nums">
                {t.mods.enabledCount}: {enabledCount} / {instance.mods.length}
              </Badge>
              {section === "installed" ? (
                <>
                  <button
                    onClick={onRescan}
                    className="fluent-btn-secondary h-8 px-3 rounded-[6px] text-[12px] font-medium flex items-center gap-1.5"
                  >
                    <RefreshCw className="w-3.5 h-3.5" />
                    {t.mods.rescan}
                  </button>
                  <button
                    onClick={addExternalMod}
                    className="fluent-btn-primary h-8 px-3.5 rounded-[6px] text-[12px] font-medium flex items-center gap-1.5"
                  >
                    <Plus className="w-3.5 h-3.5" />
                    {t.mods.addExternal}
                  </button>
                </>
              ) : (
                <button
                  onClick={handleCheckUpdates}
                  disabled={checking}
                  className="fluent-btn-primary h-8 px-3.5 rounded-[6px] text-[12px] font-medium flex items-center gap-1.5 disabled:opacity-60"
                >
                  {checking ? (
                    <Loader2 className="w-3.5 h-3.5 animate-spin" />
                  ) : (
                    <RefreshCw className="w-3.5 h-3.5" />
                  )}
                  {t.mods.checkUpdates}
                </button>
              )}
            </>
          }
        />

        <div className="inline-flex rounded-[8px] border border-[var(--border)] bg-[var(--bg-subtle)] p-1 gap-1">
          <button
            type="button"
            onClick={() => setSection("installed")}
            className={`h-7 px-3 rounded-[6px] text-[12px] font-medium transition ${
              section === "installed"
                ? "bg-[var(--bg-surface)] text-[var(--text-primary)] shadow-sm"
                : "text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
            }`}
          >
            {t.mods.tabInstalled}
          </button>
          <button
            type="button"
            onClick={() => {
              setSection("updates");
              if (!checkedOnce && !checking) {
                handleCheckUpdates();
              }
            }}
            className={`h-7 px-3 rounded-[6px] text-[12px] font-medium flex items-center gap-1.5 transition ${
              section === "updates"
                ? "bg-[var(--bg-surface)] text-[var(--text-primary)] shadow-sm"
                : "text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
            }`}
          >
            <DownloadCloud className="w-3.5 h-3.5" />
            {t.mods.tabUpdates}
          </button>
        </div>

        {section === "installed" ? (
          instance.mods.length === 0 ? (
            <div className="surface-card p-10 text-center text-[13px] text-[var(--text-secondary)]">
              {t.mods.empty}
            </div>
          ) : (
            <div className="space-y-2.5">
              {instance.mods.map((mod) => {
                const pluginUi = pluginUiByModId.get(mod.id);
                const isSpi = mod.loadKind === "host-mod-spi";
                return (
                  <ExpanderCard
                    key={mod.id}
                    open={expandedId === mod.id}
                    onToggle={() =>
                      setExpandedId(expandedId === mod.id ? null : mod.id)
                    }
                    icon={
                      <Puzzle
                        className={`w-4 h-4 ${
                          mod.enabled ? "text-[var(--accent)]" : ""
                        }`}
                      />
                    }
                    title={
                      <>
                        <span>{mod.name}</span>
                        {mod.version && (
                          <Badge tone="neutral" className="font-mono">
                            {mod.version}
                          </Badge>
                        )}
                        <Badge tone={isSpi ? "success" : "neutral"}>
                          {loadKindBadge(mod.loadKind)}
                        </Badge>
                        <Badge tone={mod.autoDiscovered ? "accent" : "warn"}>
                          {mod.autoDiscovered ? t.mods.autoBadge : t.mods.customBadge}
                        </Badge>
                        {pluginUi && (
                          <Badge tone="accent">
                            <AppWindow className="w-3 h-3" />
                            {t.mods.uiBadge}
                          </Badge>
                        )}
                        {mod.preLaunchCmd.trim() && (
                          <Badge tone="success">
                            <TerminalSquare className="w-3 h-3" />
                            Companion
                          </Badge>
                        )}
                      </>
                    }
                    subtitle={
                      <span className="font-mono">
                        {mod.jarPath}
                        {mod.premainClass ? ` · ${mod.premainClass}` : ""}
                      </span>
                    }
                    right={
                      <>
                        {pluginUi && mod.enabled && (
                          <button
                            type="button"
                            onClick={(e) => {
                              e.stopPropagation();
                              onOpenPluginUi(mod.id);
                            }}
                            className="fluent-btn-secondary h-7 px-2.5 rounded-[6px] text-[11px] font-medium flex items-center gap-1.5 text-[var(--accent-text)]"
                          >
                            <AppWindow className="w-3.5 h-3.5" />
                            {t.mods.openUi}
                          </button>
                        )}
                        <ToggleSwitch
                          checked={mod.enabled}
                          onChange={() => toggleMod(mod)}
                          label={mod.name}
                        />
                        <button
                          type="button"
                          onClick={() => removeMod(mod.id)}
                          title={t.mods.deleteMod}
                          className="p-1.5 rounded-md text-[var(--text-tertiary)] hover:text-[var(--danger-text)] hover:bg-[var(--danger-bg)] transition"
                        >
                          <Trash2 className="w-3.5 h-3.5" />
                        </button>
                      </>
                    }
                  >
                    <div className="space-y-3">
                      <div className="grid grid-cols-1 md:grid-cols-2 gap-3">
                        <div>
                          <label className="block text-[12px] font-medium text-[var(--text-secondary)] mb-1">
                            {t.mods.jarPath}
                          </label>
                          <input
                            value={mod.jarPath}
                            onChange={(e) =>
                              updateMod(mod.id, { jarPath: e.target.value })
                            }
                            className="fluent-input w-full h-8 px-2.5 text-[12px] font-mono"
                          />
                        </div>
                        <div>
                          <label className="block text-[12px] font-medium text-[var(--text-secondary)] mb-1">
                            {t.mods.agentArgs}
                          </label>
                          <input
                            value={mod.agentArgs}
                            onChange={(e) =>
                              updateMod(mod.id, { agentArgs: e.target.value })
                            }
                            placeholder="optionalKey=value"
                            className="fluent-input w-full h-8 px-2.5 text-[12px] font-mono"
                          />
                        </div>
                      </div>

                      <div className="grid grid-cols-1 md:grid-cols-2 gap-3">
                        <div>
                          <label className="block text-[12px] font-medium text-[var(--text-secondary)] mb-1">
                            {t.mods.extraClasspath}
                          </label>
                          <textarea
                            rows={2}
                            value={mod.extraClasspath.join("\n")}
                            onChange={(e) =>
                              updateMod(mod.id, {
                                extraClasspath: e.target.value
                                  .split(/\r?\n/)
                                  .map((s) => s.trim())
                                  .filter(Boolean),
                              })
                            }
                            placeholder="lumi/byte-buddy.jar"
                            className="fluent-input w-full p-2.5 text-[12px] font-mono"
                          />
                        </div>
                        <div>
                          <label className="block text-[12px] font-medium text-[var(--text-secondary)] mb-1">
                            {t.mods.extraJvmArgs}
                          </label>
                          <textarea
                            rows={2}
                            value={mod.extraJvmArgs.join("\n")}
                            onChange={(e) =>
                              updateMod(mod.id, {
                                extraJvmArgs: e.target.value
                                  .split(/\r?\n/)
                                  .map((s) => s.trim())
                                  .filter(Boolean),
                              })
                            }
                            placeholder="-Dcytus.force=true"
                            className="fluent-input w-full p-2.5 text-[12px] font-mono"
                          />
                        </div>
                      </div>

                      <div className="space-y-2">
                        <label className="block text-[12px] font-medium text-[var(--text-secondary)]">
                          {t.mods.companionCmd}
                        </label>
                        <input
                          value={mod.preLaunchCmd}
                          onChange={(e) =>
                            updateMod(mod.id, { preLaunchCmd: e.target.value })
                          }
                          placeholder="python C:\Games\beatoraja\lumi\lumi_driver.py"
                          className="fluent-input w-full h-8 px-2.5 text-[12px] font-mono"
                        />
                        <label className="inline-flex items-center gap-2 text-[12px] text-[var(--text-secondary)]">
                          <input
                            type="checkbox"
                            checked={mod.killCompanionOnExit}
                            onChange={(e) =>
                              updateMod(mod.id, {
                                killCompanionOnExit: e.target.checked,
                              })
                            }
                            className="rounded accent-[var(--accent)]"
                          />
                          {t.mods.killCompanion}
                        </label>
                      </div>
                    </div>
                  </ExpanderCard>
                );
              })}
            </div>
          )
        ) : (
          <div className="space-y-4">
            <section className="surface-card p-4 space-y-3">
              <SectionTitle>{t.mods.sourcesTitle}</SectionTitle>
              <div className="space-y-2">
                {feeds.map((feed) => {
                  const isOfficial = feed.trust === "official";
                  return (
                    <div
                      key={feed.id}
                      className="flex items-center justify-between gap-3 rounded-[6px] border border-[var(--border)] px-3 py-2"
                    >
                      <div className="min-w-0">
                        <div className="flex items-center gap-2">
                          {isOfficial ? (
                            <ShieldCheck className="w-3.5 h-3.5 text-[var(--accent)] shrink-0" />
                          ) : (
                            <Globe className="w-3.5 h-3.5 text-[var(--text-secondary)] shrink-0" />
                          )}
                          <span className="text-[13px] font-medium truncate">
                            {feed.name}
                          </span>
                          <Badge tone={isOfficial ? "accent" : "warn"}>
                            {isOfficial
                              ? t.mods.officialBadge
                              : t.mods.thirdPartyBadge}
                          </Badge>
                        </div>
                        <div className="text-[11px] font-mono text-[var(--text-tertiary)] truncate mt-0.5">
                          {feed.url}
                        </div>
                      </div>
                      {!isOfficial && (
                        <div className="flex items-center gap-2 shrink-0">
                          <ToggleSwitch
                            checked={feed.enabled}
                            onChange={() => handleToggleFeed(feed)}
                            label={feed.name}
                          />
                          <button
                            type="button"
                            onClick={() => handleRemoveFeed(feed.id)}
                            title={t.mods.deleteMod}
                            className="p-1.5 rounded-md text-[var(--text-tertiary)] hover:text-[var(--danger-text)] hover:bg-[var(--danger-bg)] transition"
                          >
                            <Trash2 className="w-3.5 h-3.5" />
                          </button>
                        </div>
                      )}
                    </div>
                  );
                })}
              </div>

              <div className="flex flex-col sm:flex-row gap-2 pt-1">
                <input
                  value={newFeedUrl}
                  onChange={(e) => setNewFeedUrl(e.target.value)}
                  placeholder={t.mods.addSourceUrl}
                  className="fluent-input flex-1 h-8 px-2.5 text-[12px] font-mono"
                />
                <input
                  value={newFeedName}
                  onChange={(e) => setNewFeedName(e.target.value)}
                  placeholder={t.mods.addSourceName}
                  className="fluent-input sm:w-40 h-8 px-2.5 text-[12px]"
                />
                <button
                  type="button"
                  onClick={handleAddFeed}
                  className="fluent-btn-secondary h-8 px-3 rounded-[6px] text-[12px] font-medium flex items-center justify-center gap-1.5 shrink-0"
                >
                  <Plus className="w-3.5 h-3.5" />
                  {t.mods.addSourceBtn}
                </button>
              </div>
            </section>

            {feedErrors.length > 0 && (
              <div className="rounded-[8px] border border-[var(--warn-border)] bg-[var(--warn-bg)] px-3.5 py-2.5 text-[12px] text-[var(--warn-text)] space-y-1">
                {feedErrors.map((err, i) => (
                  <div key={i} className="flex items-start gap-2">
                    <AlertTriangle className="w-3.5 h-3.5 mt-0.5 shrink-0" />
                    <span>{err}</span>
                  </div>
                ))}
              </div>
            )}

            <section className="surface-card p-4 space-y-3">
              <SectionTitle>{t.mods.catalogTitle}</SectionTitle>
              {!checkedOnce && !checking ? (
                <div className="py-6 text-center text-[13px] text-[var(--text-secondary)]">
                  {t.mods.catalogEmpty}
                </div>
              ) : visibleEntries.length === 0 && !checking ? (
                <div className="py-6 text-center text-[13px] text-[var(--text-secondary)]">
                  {t.mods.noModsFromFeed}
                </div>
              ) : (
                <div className="space-y-2">
                  {visibleEntries.map((item) => {
                    const key = `${item.feedId}::${item.entry.id}`;
                    const installing = installingKey === key;
                    const anyInstalling = installingKey !== null;
                    const needsE = item.missingCapabilities.includes("hostModSpi");
                    const isOfficial = item.trust === "official";
                    const canInstall =
                      item.compatible &&
                      !item.sourceConflict &&
                      !gameRunning &&
                      !anyInstalling &&
                      item.instanceId === instance.id &&
                      (!item.installedVersion || item.updateAvailable);

                    return (
                      <div
                        key={key}
                        className="flex flex-col sm:flex-row sm:items-center justify-between gap-3 rounded-[6px] border border-[var(--border)] px-3.5 py-3"
                      >
                        <div className="min-w-0 space-y-1">
                          <div className="flex flex-wrap items-center gap-1.5">
                            <span className="text-[13px] font-semibold">
                              {localized(item.entry.name, language, item.entry.id)}
                            </span>
                            <Badge tone="neutral" className="font-mono">
                              {item.installedVersion && item.updateAvailable
                                ? `${item.installedVersion} → ${item.entry.version}`
                                : `v${item.entry.version}`}
                            </Badge>
                            <Badge
                              tone={
                                item.entry.loadKind === "host-mod-spi"
                                  ? "success"
                                  : "neutral"
                              }
                            >
                              {loadKindBadge(item.entry.loadKind)}
                            </Badge>
                            <Badge tone={isOfficial ? "accent" : "warn"}>
                              {isOfficial
                                ? t.mods.officialBadge
                                : `${t.mods.thirdPartyBadge} · ${item.feedHost}`}
                            </Badge>
                            {item.stale && (
                              <Badge tone="warn">{t.mods.staleBadge}</Badge>
                            )}
                            {!item.compatible && (
                              <Badge tone="danger">
                                {needsE ? t.mods.requiresE : t.mods.incompatible}
                              </Badge>
                            )}
                            {item.sourceConflict && (
                              <Badge tone="warn">
                                {t.mods.crossSourceConflict}
                              </Badge>
                            )}
                          </div>
                          <div className="text-[12px] text-[var(--text-secondary)]">
                            {localized(item.entry.subtitle, language, item.entry.id)}
                          </div>
                          <div className="text-[11px] font-mono text-[var(--text-tertiary)] truncate">
                            {item.entry.id} · {item.entry.installDir}/{item.entry.fileName} · sha256:{item.entry.sha256.slice(0, 12)}
                          </div>
                        </div>
                        <div className="shrink-0">
                          <button
                            type="button"
                            disabled={!canInstall || installing}
                            onClick={() => handleInstallEntry(item)}
                            className={`h-8 px-3.5 rounded-[6px] text-[12px] font-medium flex items-center gap-1.5 ${
                              item.installedVersion && !item.updateAvailable
                                ? "fluent-btn-secondary opacity-70"
                                : "fluent-btn-primary disabled:opacity-50"
                            }`}
                          >
                            {installing && (
                              <Loader2 className="w-3.5 h-3.5 animate-spin" />
                            )}
                            {item.installedVersion
                              ? item.updateAvailable
                                ? t.mods.updateBtn
                                : t.mods.upToDate
                              : t.mods.installBtn}
                          </button>
                        </div>
                      </div>
                    );
                  })}
                </div>
              )}
            </section>
          </div>
        )}
      </div>
    </div>
  );
};
