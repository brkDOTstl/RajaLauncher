import React, { useEffect, useState } from "react";
import { openUrl } from "@tauri-apps/plugin-opener";
import {
  Globe,
  ExternalLink,
  Save,
  Plus,
  Trash2,
  Eye,
  EyeOff,
  CheckCircle2,
  XCircle,
  Loader2,
  AlertTriangle,
  FolderPlus,
} from "lucide-react";
import { api } from "../api";
import {
  Badge,
  PageHeader,
  SectionTitle,
  ToggleSwitch,
} from "../components/ui";
import type { Translations } from "../i18n";
import type {
  GameInstance,
  GameScanResult,
  IrAccountEntry,
  IrLoginTestResult,
  PlayerConfigPayload,
} from "../types";

interface Props {
  t: Translations;
  instance: GameInstance;
  scan: GameScanResult | null;
  activePlayerId: string;
  onSelectPlayer: (id: string) => void;
  onUpdateInstance: (next: GameInstance) => Promise<void>;
  onRescan: () => Promise<void>;
  notify: (msg: string, isError?: boolean) => void;
}

export const IrView: React.FC<Props> = ({
  t,
  instance,
  scan,
  activePlayerId,
  onSelectPlayer,
  onUpdateInstance,
  onRescan,
  notify,
}) => {
  const [playerCfg, setPlayerCfg] = useState<PlayerConfigPayload | null>(null);
  const [accounts, setAccounts] = useState<IrAccountEntry[]>([]);
  const [showPw, setShowPw] = useState<Record<number, boolean>>({});
  const [testingIdx, setTestingIdx] = useState<number | null>(null);
  const [testResults, setTestResults] = useState<Record<number, IrLoginTestResult>>({});
  const [newIrDir, setNewIrDir] = useState("");
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    if (!activePlayerId) {
      setPlayerCfg(null);
      setAccounts([]);
      return;
    }
    api
      .readPlayerConfig(instance.gameDir, activePlayerId)
      .then((res) => {
        setPlayerCfg(res);
        const seen = new Set<string>();
        const unique: IrAccountEntry[] = [];
        for (const a of res.irAccounts) {
          if (!seen.has(a.irname)) {
            seen.add(a.irname);
            unique.push(a);
          }
        }
        setAccounts(unique);
      })
      .catch((e) => notify(String(e), true));
  }, [instance.gameDir, activePlayerId]);

  const activeCore = scan?.coreJars.find(
    (j) => j.relPath === instance.selectedCoreJar
  );

  const togglePlugin = async (relPath: string) => {
    const exists = instance.enabledIrPaths.includes(relPath);
    const next = exists
      ? instance.enabledIrPaths.filter((p) => p !== relPath)
      : [...instance.enabledIrPaths, relPath];
    await onUpdateInstance({ ...instance, enabledIrPaths: next });
  };

  const addExtraDir = async () => {
    const trimmed = newIrDir.trim();
    if (!trimmed) return;
    if (!instance.extraIrDirs.includes(trimmed)) {
      await onUpdateInstance({
        ...instance,
        extraIrDirs: [...instance.extraIrDirs, trimmed],
      });
      setNewIrDir("");
      await onRescan();
    }
  };

  const removeExtraDir = async (dir: string) => {
    await onUpdateInstance({
      ...instance,
      extraIrDirs: instance.extraIrDirs.filter((d) => d !== dir),
    });
    await onRescan();
  };

  const addAccountForIr = (irname: string) => {
    if (accounts.some((a) => a.irname === irname)) return;
    setAccounts([
      ...accounts,
      {
        irname,
        userid: "",
        password: "",
        irsend: 0,
        importscore: false,
        importrival: true,
      },
    ]);
  };

  const updateAccount = (idx: number, patch: Partial<IrAccountEntry>) => {
    setAccounts((prev) => prev.map((a, i) => (i === idx ? { ...a, ...patch } : a)));
  };

  const removeAccount = (idx: number) => {
    setAccounts((prev) => prev.filter((_, i) => i !== idx));
  };

  const saveAccounts = async () => {
    if (!activePlayerId) return;
    setSaving(true);
    try {
      const updated = await api.saveIrAccounts(
        instance.gameDir,
        activePlayerId,
        accounts
      );
      setPlayerCfg(updated);
      setAccounts(updated.irAccounts);
      notify(t.app.saved);
    } catch (e) {
      notify(String(e), true);
    } finally {
      setSaving(false);
    }
  };

  const runTestLogin = async (idx: number) => {
    const acc = accounts[idx];
    if (!acc) return;
    setTestingIdx(idx);
    try {
      const plugin = scan?.irPlugins.find((p) => p.irName === acc.irname);
      const builtin = activeCore?.builtinIrs.find((b) => b.name === acc.irname);
      const res = await api.testIrLogin({
        instanceId: instance.id,
        irJarRel: plugin?.relPath ?? null,
        irName: acc.irname,
        irClass: plugin?.className ?? builtin?.className ?? null,
        userid: acc.userid,
        password: acc.password,
        playerName: String(playerCfg?.raw?.name || activePlayerId || ""),
      });
      setTestResults((prev) => ({ ...prev, [idx]: res }));
    } catch (e) {
      setTestResults((prev) => ({
        ...prev,
        [idx]: {
          success: false,
          message: String(e),
          playerName: null,
          irName: acc.irname,
        },
      }));
    } finally {
      setTestingIdx(null);
    }
  };

  const findHomeUrl = (irname: string): string => {
    const p = scan?.irPlugins.find((x) => x.irName === irname);
    if (p?.homeUrl) return p.homeUrl;
    const b = activeCore?.builtinIrs.find((x) => x.name === irname);
    return b?.homeUrl || "";
  };

  const knownIrNames = Array.from(
    new Set([
      ...(scan?.irPlugins.map((p) => p.irName) || []),
      ...(activeCore?.builtinIrs.map((b) => b.name) || []),
    ])
  );

  return (
    <div className="h-full overflow-y-auto">
      <div className="max-w-[960px] mx-auto px-6 py-5 space-y-6">
        <PageHeader
          title={t.ir.title}
          subtitle={t.ir.subtitle}
          actions={
            scan &&
            scan.players.length > 0 && (
              <div className="flex items-center gap-2">
                <span className="text-[12px] text-[var(--text-secondary)]">
                  {t.ir.playerSelector}:
                </span>
                <select
                  value={activePlayerId}
                  onChange={(e) => onSelectPlayer(e.target.value)}
                  className="fluent-input h-8 px-2.5 text-[12px] font-medium"
                >
                  {scan.players.map((p) => (
                    <option key={p.id} value={p.id}>
                      {p.name} ({p.id})
                    </option>
                  ))}
                </select>
              </div>
            )
          }
        />

        {/* IR Plugins */}
        <section>
          <SectionTitle>{t.ir.pluginSection}</SectionTitle>
          <div className="surface-card overflow-hidden">
            <div className="divide-y divide-[var(--border-subtle)]">
              {(scan?.irPlugins || []).map((ir) => {
                const enabled = instance.enabledIrPaths.includes(ir.relPath);
                const hasAccount = accounts.some((a) => a.irname === ir.irName);
                return (
                  <div
                    key={ir.relPath}
                    className="ir-plugin-row px-4 py-3 flex items-center justify-between gap-4 hover:bg-[var(--bg-surface-subtle)]/60 transition-colors"
                  >
                    <div className="flex items-center gap-3 min-w-0">
                      <div className="w-8 h-8 rounded-lg bg-[var(--bg-surface-subtle)] border border-[var(--border-subtle)] flex items-center justify-center shrink-0">
                        <Globe
                          className={`w-4 h-4 ${
                            enabled
                              ? "text-[var(--success-text)]"
                              : "text-[var(--text-tertiary)]"
                          }`}
                        />
                      </div>
                      <div className="min-w-0">
                        <div className="flex items-center gap-2 flex-wrap">
                          <span className="text-[13px] font-semibold text-[var(--text-primary)]">
                            {ir.irName}
                          </span>
                          <Badge tone="neutral" className="font-mono">
                            {ir.sourceDir}/
                          </Badge>
                          {ir.isRenamedDisabled && (
                            <Badge tone="warn">{t.ir.renamedNote}</Badge>
                          )}
                        </div>
                        <div className="text-[11px] font-mono text-[var(--text-tertiary)] truncate mt-0.5">
                          {ir.fileName}
                        </div>
                      </div>
                    </div>

                    <div className="flex items-center gap-2 shrink-0">
                      {ir.homeUrl && (
                        <button
                          onClick={() => openUrl(ir.homeUrl)}
                          title={ir.homeUrl}
                          className="fluent-btn-secondary w-7 h-7 rounded-[6px] flex items-center justify-center text-[var(--text-secondary)]"
                        >
                          <ExternalLink className="w-3.5 h-3.5" />
                        </button>
                      )}
                      {!hasAccount && (
                        <button
                          onClick={() => addAccountForIr(ir.irName)}
                          className="fluent-btn-secondary h-7 px-2.5 rounded-[6px] text-[11px] font-medium"
                        >
                          + {t.ir.addAccount}
                        </button>
                      )}
                      <ToggleSwitch
                        checked={enabled}
                        onChange={() => togglePlugin(ir.relPath)}
                        label={ir.irName}
                      />
                    </div>
                  </div>
                );
              })}
            </div>

            {/* Footer bar for Built-in IRs & Extra Scan Dirs */}
            <div className="border-t border-[var(--border-subtle)] bg-[var(--bg-surface-subtle)]/60 px-4 py-3 space-y-2.5">
              {activeCore && activeCore.builtinIrs.length > 0 && (
                <div className="flex flex-wrap items-center gap-2">
                  <span className="text-[12px] text-[var(--text-tertiary)]">
                    {t.ir.builtinSection}:
                  </span>
                  {activeCore.builtinIrs.map((b) => (
                    <span
                      key={b.className}
                      className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-[6px] bg-[var(--bg-surface)] border border-[var(--border-subtle)] text-[12px] text-[var(--text-primary)]"
                    >
                      {b.name}
                      {b.homeUrl && (
                        <button
                          onClick={() => openUrl(b.homeUrl)}
                          className="text-[var(--accent)] hover:opacity-80"
                        >
                          <ExternalLink className="w-3 h-3" />
                        </button>
                      )}
                      {!accounts.some((a) => a.irname === b.name) && (
                        <button
                          onClick={() => addAccountForIr(b.name)}
                          className="text-[var(--success-text)] font-semibold"
                        >
                          +
                        </button>
                      )}
                    </span>
                  ))}
                </div>
              )}

              <div className="flex flex-wrap items-center gap-2">
                <span className="text-[12px] text-[var(--text-tertiary)]">
                  {t.ir.extraDirsLabel}:
                </span>
                {instance.extraIrDirs.map((d) => (
                  <span
                    key={d}
                    className="inline-flex items-center gap-1 px-2 py-0.5 rounded-[5px] bg-[var(--bg-surface)] border border-[var(--border-default)] text-[11px] font-mono text-[var(--text-primary)]"
                  >
                    {d}
                    <button
                      onClick={() => removeExtraDir(d)}
                      className="text-[var(--text-tertiary)] hover:text-[var(--danger-text)]"
                    >
                      ×
                    </button>
                  </span>
                ))}
                <input
                  value={newIrDir}
                  onChange={(e) => setNewIrDir(e.target.value)}
                  onKeyDown={(e) => e.key === "Enter" && addExtraDir()}
                  placeholder="ir-gbattle-test"
                  className="fluent-input h-7 px-2.5 text-[12px] font-mono w-40"
                />
                <button
                  onClick={addExtraDir}
                  className="fluent-btn-secondary h-7 px-2.5 rounded-[6px] text-[12px] font-medium flex items-center gap-1"
                >
                  <FolderPlus className="w-3.5 h-3.5" />
                  {t.ir.addExtraDir}
                </button>
              </div>
            </div>
          </div>
        </section>

        {/* IR Accounts */}
        <section className="space-y-3">
          <SectionTitle
            right={
              <div className="flex items-center gap-2">
                <button
                  onClick={() =>
                    setAccounts([
                      ...accounts,
                      {
                        irname:
                          knownIrNames.find(
                            (n) => !accounts.some((a) => a.irname === n)
                          ) || "",
                        userid: "",
                        password: "",
                        irsend: 0,
                        importscore: false,
                        importrival: true,
                      },
                    ])
                  }
                  className="fluent-btn-secondary h-8 px-3 rounded-[6px] text-[12px] font-medium flex items-center gap-1"
                >
                  <Plus className="w-3.5 h-3.5" />
                  {t.ir.addAccount}
                </button>
                <button
                  onClick={saveAccounts}
                  disabled={saving || !activePlayerId}
                  className="fluent-btn-primary h-8 px-3.5 rounded-[6px] text-[12px] font-medium flex items-center gap-1.5 disabled:opacity-40"
                >
                  <Save className="w-3.5 h-3.5" />
                  {t.ir.saveAccounts}
                </button>
              </div>
            }
          >
            {t.ir.accountSection}
          </SectionTitle>

          {playerCfg && playerCfg.duplicateIrCount > 0 && (
            <div className="rounded-[8px] border border-[var(--warn-border)] bg-[var(--warn-bg)] text-[var(--warn-text)] px-3.5 py-2.5 text-[12px] flex items-center gap-2">
              <AlertTriangle className="w-4 h-4 shrink-0" />
              <span>
                {t.ir.dedupWarning} ({playerCfg.duplicateIrCount})
              </span>
            </div>
          )}

          {!activePlayerId ? (
            <div className="surface-card p-6 text-[13px] text-[var(--text-secondary)]">
              {t.ir.noPlayers}
            </div>
          ) : (
            <div className="space-y-3">
              {accounts.map((acc, idx) => {
                const home = findHomeUrl(acc.irname);
                const result = testResults[idx];
                return (
                  <div key={idx} className="surface-card p-4 space-y-3.5">
                    <div className="flex flex-wrap items-center justify-between gap-2 pb-3 border-b border-[var(--border-subtle)]">
                      <div className="flex items-center gap-2">
                        <input
                          list="known-ir-names"
                          value={acc.irname}
                          onChange={(e) =>
                            updateAccount(idx, { irname: e.target.value })
                          }
                          placeholder="BMS-IR / MinIR / MochaIR"
                          className="fluent-input h-8 px-3 text-[13px] font-semibold w-52"
                        />
                        {home && (
                          <button
                            onClick={() => openUrl(home)}
                            className="fluent-btn-secondary h-8 px-2.5 rounded-[6px] text-[12px] flex items-center gap-1.5"
                          >
                            <ExternalLink className="w-3.5 h-3.5 text-[var(--text-secondary)]" />
                            {t.ir.openSite}
                          </button>
                        )}
                      </div>

                      <div className="flex items-center gap-1.5">
                        <button
                          onClick={() => runTestLogin(idx)}
                          disabled={testingIdx === idx || !acc.irname.trim()}
                          className="fluent-btn-secondary h-8 px-3 rounded-[6px] text-[12px] font-medium flex items-center gap-1.5 disabled:opacity-40"
                        >
                          {testingIdx === idx ? (
                            <Loader2 className="w-3.5 h-3.5 animate-spin text-[var(--accent)]" />
                          ) : (
                            <CheckCircle2 className="w-3.5 h-3.5 text-[var(--accent)]" />
                          )}
                          {testingIdx === idx ? t.ir.testing : t.ir.testLogin}
                        </button>
                        <button
                          onClick={() => removeAccount(idx)}
                          className="p-1.5 rounded-md text-[var(--text-tertiary)] hover:text-[var(--danger-text)] hover:bg-[var(--danger-bg)] transition"
                        >
                          <Trash2 className="w-4 h-4" />
                        </button>
                      </div>
                    </div>

                    <div className="grid grid-cols-1 md:grid-cols-3 gap-3">
                      <div>
                        <label className="block text-[12px] font-medium text-[var(--text-secondary)] mb-1">
                          {t.ir.userId}
                        </label>
                        <input
                          value={acc.userid}
                          onChange={(e) =>
                            updateAccount(idx, { userid: e.target.value })
                          }
                          className="fluent-input w-full h-8 px-2.5 text-[12px]"
                        />
                      </div>
                      <div>
                        <label className="block text-[12px] font-medium text-[var(--text-secondary)] mb-1">
                          {t.ir.password}
                        </label>
                        <div className="relative">
                          <input
                            type={showPw[idx] ? "text" : "password"}
                            value={acc.password}
                            onChange={(e) =>
                              updateAccount(idx, { password: e.target.value })
                            }
                            className="fluent-input w-full h-8 pl-2.5 pr-8 text-[12px]"
                          />
                          <button
                            type="button"
                            onClick={() =>
                              setShowPw((p) => ({ ...p, [idx]: !p[idx] }))
                            }
                            className="absolute right-2 top-1/2 -translate-y-1/2 text-[var(--text-tertiary)] hover:text-[var(--text-primary)]"
                          >
                            {showPw[idx] ? (
                              <EyeOff className="w-3.5 h-3.5" />
                            ) : (
                              <Eye className="w-3.5 h-3.5" />
                            )}
                          </button>
                        </div>
                      </div>
                      <div>
                        <label className="block text-[12px] font-medium text-[var(--text-secondary)] mb-1">
                          {t.ir.sendMode}
                        </label>
                        <select
                          value={acc.irsend}
                          onChange={(e) =>
                            updateAccount(idx, { irsend: Number(e.target.value) })
                          }
                          className="fluent-input w-full h-8 px-2.5 text-[12px]"
                        >
                          <option value={0}>{t.ir.sendAlways}</option>
                          <option value={1}>{t.ir.sendComplete}</option>
                          <option value={2}>{t.ir.sendUpdate}</option>
                        </select>
                      </div>
                    </div>

                    <div className="flex flex-wrap items-center gap-6 pt-0.5">
                      <label className="inline-flex items-center gap-2 text-[12px] text-[var(--text-secondary)]">
                        <input
                          type="checkbox"
                          checked={acc.importscore}
                          onChange={(e) =>
                            updateAccount(idx, { importscore: e.target.checked })
                          }
                          className="rounded accent-[var(--accent)]"
                        />
                        {t.ir.importScore}
                      </label>
                      <label className="inline-flex items-center gap-2 text-[12px] text-[var(--text-secondary)]">
                        <input
                          type="checkbox"
                          checked={acc.importrival}
                          onChange={(e) =>
                            updateAccount(idx, { importrival: e.target.checked })
                          }
                          className="rounded accent-[var(--accent)]"
                        />
                        {t.ir.importRival}
                      </label>
                    </div>

                    {result && (
                      <div
                        className={`text-[12px] px-3 py-2 rounded-[7px] border flex items-center gap-2 ${
                          result.success
                            ? "bg-[var(--success-bg)] border-[var(--success-border)] text-[var(--success-text)]"
                            : "bg-[var(--danger-bg)] border-[var(--danger-border)] text-[var(--danger-text)]"
                        }`}
                      >
                        {result.success ? (
                          <CheckCircle2 className="w-4 h-4 shrink-0" />
                        ) : (
                          <XCircle className="w-4 h-4 shrink-0" />
                        )}
                        <span>
                          {result.playerName ? `[${result.playerName}] ` : ""}
                          {result.message}
                        </span>
                      </div>
                    )}
                  </div>
                );
              })}
              <datalist id="known-ir-names">
                {knownIrNames.map((n) => (
                  <option key={n} value={n} />
                ))}
              </datalist>
            </div>
          )}
        </section>
      </div>
    </div>
  );
};
