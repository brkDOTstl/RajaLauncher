import React, { useMemo, useState } from "react";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import {
  AppWindow,
  DownloadCloud,
  Plus,
  Puzzle,
  RefreshCw,
  TerminalSquare,
  Trash2,
} from "lucide-react";
import { api } from "../api";
import {
  Badge,
  ExpanderCard,
  PageHeader,
  ToggleSwitch,
} from "../components/ui";
import { ModUpdatesPanel, localized } from "../components/ModUpdatesPanel";
import type { Translations } from "../i18n";
import type {
  GameInstance,
  Language,
  ModAgentConfig,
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

function loadKindBadge(kind?: string): string {
  if (kind === "host-mod-spi") return "SPI";
  if (kind === "ir-plugin") return "IR";
  return "Agent";
}

function normalizeJarKey(jarPath: string): string {
  return jarPath.trim().replace(/\\/g, "/").replace(/^\.\//, "").toLowerCase();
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

  const { pluginUiByModId, pluginUiByJarPath } = useMemo(() => {
    const byId = new Map<string, PluginUiDescriptor>();
    const byJar = new Map<string, PluginUiDescriptor>();
    for (const p of pluginUis) {
      byId.set(p.modId, p);
      if (p.jarPath) {
        byJar.set(normalizeJarKey(p.jarPath), p);
      }
    }
    return { pluginUiByModId: byId, pluginUiByJarPath: byJar };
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
              {section === "installed" && (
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
            onClick={() => setSection("updates")}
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
                const pluginUi =
                  pluginUiByModId.get(mod.id) ??
                  pluginUiByJarPath.get(normalizeJarKey(mod.jarPath));
                const displayName = localized(pluginUi?.name, language, mod.name);
                const displayVersion = mod.version || pluginUi?.version || null;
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
                        <span>{displayName}</span>
                        {displayVersion && (
                          <Badge tone="neutral" className="font-mono">
                            {displayVersion}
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
                              onOpenPluginUi(pluginUi.modId);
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
                          label={displayName}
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
          <ModUpdatesPanel
            key={instance.id}
            t={t}
            language={language}
            instance={instance}
            gameRunning={gameRunning}
            onRescan={onRescan}
            notify={notify}
          />
        )}
      </div>
    </div>
  );
};
