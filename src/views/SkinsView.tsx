import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  Palette,
  Save,
  RefreshCw,
  Search,
  ChevronLeft,
  ChevronRight,
  RotateCcw,
  Eye,
  SlidersHorizontal,
  Image as ImageIcon,
  Settings2,
  Loader2,
  User,
  Sparkles,
  LayoutGrid,
} from "lucide-react";
import { api, isTauriEnv } from "../api";
import { Badge, PageHeader, SignedIntInput } from "../components/ui";
import { SkinPartPreview, type PreviewTarget } from "../components/SkinPartPreview";
import type { Translations } from "../i18n";
import type {
  GameInstance,
  GameScanResult,
  SkinCustomFileDef,
  SkinCustomOffsetDef,
  SkinDetailPayload,
  SkinListItem,
  SkinOffsetValue,
  SkinPropertyValues,
  SkinSlotConfig,
} from "../types";

interface Props {
  t: Translations;
  instance: GameInstance;
  scan: GameScanResult | null;
  activePlayerId: string;
  onSelectPlayer: (id: string) => void;
  notify: (msg: string, isError?: boolean) => void;
}

const SKIN_SLOTS: Array<{ id: number; label: string }> = [
  { id: 0, label: "7Keys (SP)" },
  { id: 1, label: "5Keys" },
  { id: 2, label: "14Keys (DP)" },
  { id: 3, label: "10Keys" },
  { id: 4, label: "9Keys (PMS)" },
  { id: 5, label: "Music Select" },
  { id: 6, label: "Decide" },
  { id: 7, label: "Result" },
  { id: 8, label: "Key Config" },
  { id: 9, label: "Skin Select" },
  { id: 15, label: "Course Result" },
  { id: 16, label: "24Keys" },
  { id: 17, label: "24Keys Double" },
];

type FilterTab = "all" | "files" | "offsets" | "options";

function normPath(p: string): string {
  return p.replace(/\\/g, "/").trim().toLowerCase();
}

function fileStem(name: string): string {
  const dot = name.lastIndexOf(".");
  return dot > 0 ? name.slice(0, dot).toLowerCase() : name.toLowerCase();
}

function resolveChoiceFileName(
  choices: SkinCustomFileDef["choices"],
  rawVal: string
): string {
  if (!rawVal || rawVal.toLowerCase() === "random") return rawVal;
  const low = rawVal.toLowerCase();
  const exact = choices.find((c) => c.fileName.toLowerCase() === low);
  if (exact) return exact.fileName;
  const stem = fileStem(rawVal);
  const byStem = choices.find((c) => fileStem(c.fileName) === stem);
  return byStem ? byStem.fileName : rawVal;
}

const SLOT_TO_MODE_KEY: Record<number, string> = {
  0: "mode7",
  1: "mode5",
  2: "mode14",
  3: "mode10",
  4: "mode9",
  16: "mode24",
  17: "mode24double",
};

function emptyOffset(name: string): SkinOffsetValue {
  return { name, x: 0, y: 0, w: 0, h: 0, r: 0, a: 0 };
}

function isOffsetNonZero(ov: SkinOffsetValue): boolean {
  return ov.x !== 0 || ov.y !== 0 || ov.w !== 0 || ov.h !== 0 || ov.r !== 0 || ov.a !== 0;
}

function formatOffsetSummary(ov: SkinOffsetValue, def: SkinCustomOffsetDef): string {
  const parts: string[] = [];
  if (def.x && ov.x !== 0) parts.push(`X:${ov.x > 0 ? "+" : ""}${ov.x}`);
  if (def.y && ov.y !== 0) parts.push(`Y:${ov.y > 0 ? "+" : ""}${ov.y}`);
  if (def.w && ov.w !== 0) parts.push(`W:${ov.w > 0 ? "+" : ""}${ov.w}`);
  if (def.h && ov.h !== 0) parts.push(`H:${ov.h > 0 ? "+" : ""}${ov.h}`);
  if (def.r && ov.r !== 0) parts.push(`R:${ov.r > 0 ? "+" : ""}${ov.r}`);
  if (def.a && ov.a !== 0) parts.push(`A:${ov.a > 0 ? "+" : ""}${ov.a}`);
  return parts.join(" ");
}

function axisConfig(axis: "x" | "y" | "w" | "h" | "r" | "a", offsetName: string) {
  const lower = offsetName.toLowerCase();
  const isBombSize = /bomb|ボム|炸弹/.test(lower) && axis === "w";
  const isBrightness0To255 = /0[~～-]255|明るさ|brightness|dim/.test(lower) && axis === "a";
  const isPositiveHeight = /デフォルト値|0以下/.test(lower) && axis === "h";
  if (isBombSize) {
    return { label: "W (%)", min: 0, max: 200, step: 1 };
  }
  if (isBrightness0To255) {
    return { label: "A", min: 0, max: 255, step: 1 };
  }
  if (isPositiveHeight) {
    return { label: "H (px)", min: 0, max: 120, step: 1 };
  }
  switch (axis) {
    case "x":
      return { label: "X", min: -400, max: 400, step: 1 };
    case "y":
      return { label: "Y", min: -400, max: 500, step: 1 };
    case "w":
      return { label: "W", min: -200, max: 250, step: 1 };
    case "h":
      return { label: "H", min: -200, max: 250, step: 1 };
    case "r":
      return { label: "R", min: -180, max: 180, step: 1 };
    case "a":
      return { label: "A", min: -255, max: 255, step: 1 };
  }
}

export const SkinsView: React.FC<Props> = ({
  t,
  instance,
  scan,
  activePlayerId,
  onSelectPlayer,
  notify,
}) => {
  const [allSkins, setAllSkins] = useState<SkinListItem[]>([]);
  const [playerSlots, setPlayerSlots] = useState<SkinSlotConfig[]>([]);
  const [playerRaw, setPlayerRaw] = useState<Record<string, any> | null>(null);
  const [scanningList, setScanningList] = useState(false);

  const [slotIndex, setSlotIndex] = useState<number>(0);
  const [selectedSkinPath, setSelectedSkinPath] = useState<string>("");

  const [detail, setDetail] = useState<SkinDetailPayload | null>(null);
  const [loadingDetail, setLoadingDetail] = useState(false);

  // Editable property state for the currently active skin
  const [optionValues, setOptionValues] = useState<Record<string, number>>({});
  const [fileValues, setFileValues] = useState<Record<string, string>>({});
  const [offsetValues, setOffsetValues] = useState<Record<string, SkinOffsetValue>>({});
  const [dirty, setDirty] = useState(false);
  const [saving, setSaving] = useState(false);

  // UI filters & active preview selection
  const [filterTab, setFilterTab] = useState<FilterTab>("all");
  const [search, setSearch] = useState("");
  const [focusKey, setFocusKey] = useState<
    | { kind: "overview" }
    | { kind: "file"; name: string }
    | { kind: "offset"; id: number; name: string }
  >({ kind: "overview" });

  const inspectReqIdRef = useRef(0);
  const optionReevalTimerRef = useRef<number | null>(null);

  // Build SkinPropertyValues payload from current state + detail schema
  const buildPropertyPayload = useCallback(
    (
      d: SkinDetailPayload,
      opts: Record<string, number>,
      files: Record<string, string>,
      offs: Record<string, SkinOffsetValue>
    ): SkinPropertyValues => ({
      option: d.options.map((o) => ({
        name: o.name,
        value: opts[o.name] ?? o.defaultOption,
      })),
      file: d.files.map((f) => ({
        name: f.name,
        path: files[f.name] ?? f.defaultName ?? "",
      })),
      offset: d.offsets.map((o) => {
        const cur = offs[o.name] || emptyOffset(o.name);
        return {
          name: o.name,
          x: cur.x,
          y: cur.y,
          w: cur.w,
          h: cur.h,
          r: cur.r,
          a: cur.a,
        };
      }),
    }),
    []
  );

  // Hydrate editable maps from SkinDetailPayload + saved SkinPropertyValues
  const hydrateValues = useCallback(
    (d: SkinDetailPayload, saved?: SkinPropertyValues | null) => {
      const nextOpts: Record<string, number> = {};
      for (const o of d.options) {
        const found = saved?.option.find((x) => x.name === o.name);
        nextOpts[o.name] = found ? found.value : o.defaultOption;
      }

      const nextFiles: Record<string, string> = {};
      for (const f of d.files) {
        const found = saved?.file.find((x) => x.name === f.name);
        const raw = found ? found.path : f.defaultName || f.choices[0]?.fileName || "";
        nextFiles[f.name] = resolveChoiceFileName(f.choices, raw);
      }

      const nextOffsets: Record<string, SkinOffsetValue> = {};
      for (const o of d.offsets) {
        const found = saved?.offset.find((x) => x.name === o.name);
        nextOffsets[o.name] = found
          ? { ...found }
          : emptyOffset(o.name);
      }

      setOptionValues(nextOpts);
      setFileValues(nextFiles);
      setOffsetValues(nextOffsets);
    },
    []
  );

  // Inspect a specific skin path with optional saved properties
  const loadSkinDetail = useCallback(
    async (
      skinPath: string,
      props?: SkinPropertyValues | null,
      preserveUserEdits = false
    ) => {
      if (!skinPath) {
        setDetail(null);
        return;
      }
      const reqId = ++inspectReqIdRef.current;
      setLoadingDetail(true);
      try {
        const res = await api.inspectSkinDetail(instance.id, skinPath, props ?? null);
        if (reqId !== inspectReqIdRef.current) return;
        setDetail(res);
        if (!preserveUserEdits) {
          hydrateValues(res, props);
          setDirty(false);
          // Pick a great initial preview target:
          // Play skins with lanes -> Overview (live lanes + scrolling notes + judge)
          // Otherwise if it has custom files -> first file part
          if (res.lanes.length > 0) {
            setFocusKey({ kind: "overview" });
          } else if (res.files.length > 0) {
            setFocusKey({ kind: "file", name: res.files[0].name });
          } else {
            setFocusKey({ kind: "overview" });
          }
        }
      } catch (e) {
        if (reqId === inspectReqIdRef.current) {
          notify(String(e), true);
        }
      } finally {
        if (reqId === inspectReqIdRef.current) {
          setLoadingDetail(false);
        }
      }
    },
    [hydrateValues, instance.id, notify]
  );

  // Initial scan of all skins + player's configured skin slots
  const refreshAll = useCallback(async () => {
    if (!isTauriEnv()) return;
    setScanningList(true);
    try {
      const [skinsRes, slotsRes, pcfgRes] = await Promise.all([
        api.scanAllSkins(instance.id),
        activePlayerId
          ? api.readPlayerSkins(instance.gameDir, activePlayerId)
          : Promise.resolve<SkinSlotConfig[]>([]),
        activePlayerId
          ? api.readPlayerConfig(instance.gameDir, activePlayerId).catch(() => null)
          : Promise.resolve(null),
      ]);
      setAllSkins(skinsRes);
      setPlayerSlots(slotsRes);
      setPlayerRaw(pcfgRes?.raw || null);

      // Determine skin for current slotIndex
      const currentSlot = slotsRes.find((s) => s.slotIndex === slotIndex);
      if (currentSlot?.path) {
        setSelectedSkinPath(currentSlot.path);
        await loadSkinDetail(currentSlot.path, currentSlot.properties, false);
      } else {
        const matching = skinsRes.filter((s) => s.skinTypeId === slotIndex);
        if (matching.length > 0) {
          const p = matching[0].path;
          setSelectedSkinPath(p);
          const hist = activePlayerId
            ? await api.lookupSkinHistory(instance.gameDir, activePlayerId, p).catch(() => null)
            : null;
          await loadSkinDetail(p, hist, false);
        } else {
          setSelectedSkinPath("");
          setDetail(null);
        }
      }
    } catch (e) {
      notify(String(e), true);
    } finally {
      setScanningList(false);
    }
  }, [activePlayerId, instance.gameDir, instance.id, loadSkinDetail, notify, slotIndex]);

  useEffect(() => {
    refreshAll();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [instance.id, activePlayerId]);

  // Cleanup debounce timer on unmount
  useEffect(() => {
    return () => {
      if (optionReevalTimerRef.current) {
        window.clearTimeout(optionReevalTimerRef.current);
      }
    };
  }, []);

  // Skins available for the currently chosen slot
  const slotSkins = useMemo(() => {
    const filtered = allSkins.filter((s) => s.skinTypeId === slotIndex);
    // Ensure currently configured path is always selectable even if outside standard scan
    if (
      selectedSkinPath &&
      !filtered.some((s) => normPath(s.path) === normPath(selectedSkinPath))
    ) {
      const existing = allSkins.find((s) => normPath(s.path) === normPath(selectedSkinPath));
      if (existing) {
        return [existing, ...filtered];
      }
    }
    return filtered;
  }, [allSkins, selectedSkinPath, slotIndex]);

  // Switch slot handler
  const handleSelectSlot = async (nextSlot: number) => {
    setSlotIndex(nextSlot);
    setSearch("");
    const savedSlot = playerSlots.find((s) => s.slotIndex === nextSlot);
    if (savedSlot?.path) {
      setSelectedSkinPath(savedSlot.path);
      await loadSkinDetail(savedSlot.path, savedSlot.properties, false);
      return;
    }
    const matching = allSkins.filter((s) => s.skinTypeId === nextSlot);
    if (matching.length > 0) {
      const p = matching[0].path;
      setSelectedSkinPath(p);
      const hist = activePlayerId
        ? await api.lookupSkinHistory(instance.gameDir, activePlayerId, p).catch(() => null)
        : null;
      await loadSkinDetail(p, hist, false);
    } else {
      setSelectedSkinPath("");
      setDetail(null);
      setDirty(false);
    }
  };

  // Switch skin within current slot
  const handleSelectSkin = async (nextPath: string) => {
    setSelectedSkinPath(nextPath);
    if (!nextPath) {
      setDetail(null);
      return;
    }
    const savedSlot = playerSlots.find(
      (s) => s.slotIndex === slotIndex && normPath(s.path) === normPath(nextPath)
    );
    let props: SkinPropertyValues | null = savedSlot?.properties ?? null;
    if (!props && activePlayerId) {
      props = await api
        .lookupSkinHistory(instance.gameDir, activePlayerId, nextPath)
        .catch(() => null);
    }
    await loadSkinDetail(nextPath, props, false);
    // Mark dirty if this differs from currently persisted slot path
    const persisted = playerSlots.find((s) => s.slotIndex === slotIndex);
    if (!persisted || normPath(persisted.path) !== normPath(nextPath)) {
      setDirty(true);
    }
  };

  // Change a custom file part & immediately focus it in the live preview
  const handleFileChange = (fileDef: SkinCustomFileDef, nextVal: string) => {
    setFileValues((prev) => ({ ...prev, [fileDef.name]: nextVal }));
    setFocusKey({ kind: "file", name: fileDef.name });
    setDirty(true);
  };

  // Rapidly cycle through file choices with < / > arrows
  const handleCycleFile = (fileDef: SkinCustomFileDef, delta: number) => {
    const names = fileDef.choices.map((c) => c.fileName);
    if (names.length === 0) return;
    const cur = fileValues[fileDef.name] || fileDef.defaultName || "";
    const curIdx = names.findIndex((n) => n.toLowerCase() === cur.toLowerCase());
    const nextIdx =
      curIdx < 0
        ? delta > 0
          ? 0
          : names.length - 1
        : (curIdx + delta + names.length) % names.length;
    handleFileChange(fileDef, names[nextIdx]);
  };

  // Change an offset axis & immediately focus that offset in the live preview
  const handleOffsetAxisChange = (
    offsetDef: SkinCustomOffsetDef,
    axis: "x" | "y" | "w" | "h" | "r" | "a",
    val: number
  ) => {
    const clamped = Number.isFinite(val) ? Math.round(val) : 0;
    setOffsetValues((prev) => {
      const cur = prev[offsetDef.name] || emptyOffset(offsetDef.name);
      return {
        ...prev,
        [offsetDef.name]: { ...cur, name: offsetDef.name, [axis]: clamped },
      };
    });
    setFocusKey({ kind: "offset", id: offsetDef.id, name: offsetDef.name });
    setDirty(true);
  };

  const handleResetOffset = (offsetDef: SkinCustomOffsetDef) => {
    setOffsetValues((prev) => ({
      ...prev,
      [offsetDef.name]: emptyOffset(offsetDef.name),
    }));
    setFocusKey({ kind: "offset", id: offsetDef.id, name: offsetDef.name });
    setDirty(true);
  };

  // Change a custom option & debounce re-inspection so layout-affecting Lua options refresh preview geometry
  const handleOptionChange = (optName: string, nextVal: number) => {
    const nextOpts = { ...optionValues, [optName]: nextVal };
    setOptionValues(nextOpts);
    setDirty(true);

    if (!detail || !selectedSkinPath) return;
    if (optionReevalTimerRef.current) {
      window.clearTimeout(optionReevalTimerRef.current);
    }
    const payload = buildPropertyPayload(detail, nextOpts, fileValues, offsetValues);
    optionReevalTimerRef.current = window.setTimeout(() => {
      loadSkinDetail(selectedSkinPath, payload, true);
    }, 320);
  };

  // Save current skin slot & skinHistory to config_player.json
  const handleSave = async () => {
    if (!activePlayerId || !detail || !selectedSkinPath) return;
    setSaving(true);
    try {
      const properties = buildPropertyPayload(detail, optionValues, fileValues, offsetValues);
      const updated = await api.savePlayerSkinSlot(instance.gameDir, activePlayerId, {
        slotIndex,
        path: selectedSkinPath,
        properties,
      });
      setPlayerSlots(updated);
      setDirty(false);
      notify(`${t.app.saved}: ${detail.header.name}`);
    } catch (e) {
      notify(String(e), true);
    } finally {
      setSaving(false);
    }
  };

  // Filtered customization items
  const q = search.trim().toLowerCase();
  const filteredFiles = useMemo(() => {
    if (!detail) return [];
    if (!q) return detail.files;
    return detail.files.filter(
      (f) => f.name.toLowerCase().includes(q) || f.pattern.toLowerCase().includes(q)
    );
  }, [detail, q]);

  const filteredOffsets = useMemo(() => {
    if (!detail) return [];
    if (!q) return detail.offsets;
    return detail.offsets.filter((o) => o.name.toLowerCase().includes(q));
  }, [detail, q]);

  const filteredOptions = useMemo(() => {
    if (!detail) return [];
    if (!q) return detail.options;
    return detail.options.filter(
      (o) =>
        o.name.toLowerCase().includes(q) ||
        o.contents.some((c) => c.toLowerCase().includes(q))
    );
  }, [detail, q]);

  // Compute live PreviewTarget from focusKey + latest live state
  const livePreviewTarget: PreviewTarget = useMemo(() => {
    if (!detail) return { kind: "overview" };
    if (focusKey.kind === "file") {
      const fdef = detail.files.find((f) => f.name === focusKey.name);
      if (fdef) {
        return {
          kind: "file",
          fileDef: fdef,
          selectedFile: fileValues[fdef.name] ?? fdef.defaultName ?? "",
        };
      }
    }
    if (focusKey.kind === "offset") {
      const odef =
        detail.offsets.find((o) => o.id === focusKey.id && o.name === focusKey.name) ||
        detail.offsets.find((o) => o.name === focusKey.name);
      if (odef) {
        return {
          kind: "offset",
          offsetDef: odef,
          offsetVal: offsetValues[odef.name] || emptyOffset(odef.name),
        };
      }
    }
    return { kind: "overview" };
  }, [detail, fileValues, focusKey, offsetValues]);

  const playerLiftPct = useMemo(() => {
    const modeKey = SLOT_TO_MODE_KEY[slotIndex];
    if (!modeKey || !playerRaw) return 0;
    const pc = playerRaw[modeKey]?.playconfig;
    if (pc?.enablelift && typeof pc.lift === "number" && pc.lift > 0) {
      return Math.round(pc.lift * 100);
    }
    return 0;
  }, [playerRaw, slotIndex]);

  const showFiles = filterTab === "all" || filterTab === "files";
  const showOffsets = filterTab === "all" || filterTab === "offsets";
  const showOptions = filterTab === "all" || filterTab === "options";

  return (
    <div className="h-full flex flex-col overflow-hidden">
      <div className="px-6 pt-5 pb-3 shrink-0 space-y-3.5 max-w-[1440px] w-full mx-auto">
        <PageHeader
          title={t.skins.title}
          subtitle={t.skins.subtitle}
          actions={
            <>
              {scan && scan.players.length > 0 && (
                <div className="fluent-input h-9 px-2.5 flex items-center gap-1.5">
                  <User className="w-3.5 h-3.5 text-[var(--text-tertiary)] shrink-0" />
                  <select
                    aria-label={t.player.editingPlayerLabel}
                    value={activePlayerId}
                    onChange={(e) => onSelectPlayer(e.target.value)}
                    className="bg-transparent text-[12px] font-medium text-[var(--text-primary)] focus:outline-none"
                  >
                    {scan.players.map((p) => (
                      <option key={p.id} value={p.id}>
                        {p.name || p.id}
                      </option>
                    ))}
                  </select>
                </div>
              )}

              <button
                onClick={refreshAll}
                disabled={scanningList || !isTauriEnv()}
                className="fluent-btn-secondary h-9 px-3 rounded-[6px] text-[12px] font-medium flex items-center gap-1.5 disabled:opacity-50"
              >
                <RefreshCw className={`w-3.5 h-3.5 ${scanningList ? "animate-spin" : ""}`} />
                {t.skins.rescanSkins}
              </button>

              <button
                onClick={handleSave}
                disabled={saving || !detail || !activePlayerId}
                className="fluent-btn-primary h-9 px-4 rounded-[6px] text-[12px] font-medium flex items-center gap-1.5 disabled:opacity-50 relative"
              >
                {saving ? (
                  <Loader2 className="w-3.5 h-3.5 animate-spin" />
                ) : (
                  <Save className="w-3.5 h-3.5" />
                )}
                {t.skins.saveSkin}
                {dirty && (
                  <span className="w-2 h-2 rounded-full bg-amber-300 ring-2 ring-[var(--accent)]" />
                )}
              </button>
            </>
          }
        />

        {/* Slot + Skin Selector Bar */}
        <div className="surface-card px-4 py-3 flex flex-wrap items-center gap-3">
          <div className="flex items-center gap-2 min-w-[190px]">
            <span className="text-[12px] font-medium text-[var(--text-secondary)] shrink-0">
              {t.skins.slotLabel}
            </span>
            <select
              value={slotIndex}
              onChange={(e) => handleSelectSlot(Number(e.target.value))}
              className="fluent-input h-8 px-2.5 text-[12px] font-medium flex-1 min-w-[140px]"
            >
              {SKIN_SLOTS.map((slot) => {
                const count = allSkins.filter((s) => s.skinTypeId === slot.id).length;
                const configured = playerSlots.some((ps) => ps.slotIndex === slot.id);
                return (
                  <option key={slot.id} value={slot.id}>
                    {slot.label} ({count}){configured ? " ✓" : ""}
                  </option>
                );
              })}
            </select>
          </div>

          <div className="flex items-center gap-2 flex-1 min-w-[260px]">
            <span className="text-[12px] font-medium text-[var(--text-secondary)] shrink-0">
              {t.skins.skinLabel}
            </span>
            <select
              value={selectedSkinPath}
              onChange={(e) => handleSelectSkin(e.target.value)}
              disabled={slotSkins.length === 0 && !selectedSkinPath}
              className="fluent-input h-8 px-2.5 text-[12px] font-medium flex-1 min-w-0 truncate"
            >
              {slotSkins.length === 0 && !selectedSkinPath && (
                <option value="">{t.skins.noSkinsForSlot}</option>
              )}
              {selectedSkinPath &&
                !slotSkins.some((s) => normPath(s.path) === normPath(selectedSkinPath)) && (
                  <option value={selectedSkinPath}>{selectedSkinPath}</option>
                )}
              {slotSkins.map((sk) => (
                <option key={sk.path} value={sk.path}>
                  {sk.name}
                  {sk.author ? ` — ${sk.author}` : ""} [{sk.format.toUpperCase()}]
                </option>
              ))}
            </select>
          </div>

          {detail && (
            <div className="flex items-center gap-1.5 shrink-0">
              <Badge tone="accent">{detail.header.format.toUpperCase()}</Badge>
              <Badge tone="neutral">
                {detail.canvasW}×{detail.canvasH}
              </Badge>
              {loadingDetail && (
                <span className="inline-flex items-center gap-1 text-[11px] text-[var(--accent-text)] ml-1">
                  <Loader2 className="w-3.5 h-3.5 animate-spin" />
                </span>
              )}
            </div>
          )}
        </div>
      </div>

      {/* Main Master-Detail Split Workspace */}
      <div className="flex-1 min-h-0 px-6 pb-5 max-w-[1440px] w-full mx-auto">
        {!detail ? (
          <div className="surface-card h-full flex flex-col items-center justify-center p-10 text-center">
            {loadingDetail || scanningList ? (
              <>
                <Loader2 className="w-8 h-8 text-[var(--accent)] animate-spin mb-3" />
                <div className="text-[14px] font-medium text-[var(--text-primary)]">
                  {t.skins.scanning}
                </div>
              </>
            ) : (
              <>
                <div className="w-12 h-12 rounded-xl bg-[var(--accent-soft)] text-[var(--accent)] flex items-center justify-center mb-3">
                  <Palette className="w-6 h-6" />
                </div>
                <div className="text-[14px] font-medium text-[var(--text-primary)]">
                  {slotSkins.length === 0 ? t.skins.noSkinsForSlot : t.skins.selectSkinHint}
                </div>
                <p className="text-[12px] text-[var(--text-tertiary)] mt-1 max-w-md">
                  {isTauriEnv() ? t.skins.clickToPreview : t.skins.desktopHint}
                </p>
              </>
            )}
          </div>
        ) : (
          <div className="grid h-full min-h-0 grid-cols-1 gap-4 overflow-y-auto min-[960px]:grid-cols-[minmax(0,1fr)_clamp(280px,42%,450px)] min-[960px]:grid-rows-[minmax(0,1fr)]">
            {/* LEFT PANE: Scrollable Parts, Offsets & Options */}
            <div className="flex min-h-0 min-w-0 flex-col">
              {/* Filter Tabs + Search */}
              <div className="flex flex-wrap items-center justify-between gap-2 mb-3 shrink-0">
                <div className="inline-flex items-center p-0.5 rounded-[7px] bg-[var(--bg-surface-subtle)] border border-[var(--border-subtle)] text-[12px]">
                  {(
                    [
                      { id: "all" as const, label: t.skins.tabAll, count: detail.files.length + detail.offsets.length + detail.options.length },
                      { id: "files" as const, label: t.skins.tabFiles, count: detail.files.length },
                      { id: "offsets" as const, label: t.skins.tabOffsets, count: detail.offsets.length },
                      { id: "options" as const, label: t.skins.tabOptions, count: detail.options.length },
                    ] as const
                  ).map((item) => (
                    <button
                      key={item.id}
                      onClick={() => setFilterTab(item.id)}
                      className={`px-2.5 py-1 rounded-[5px] font-medium flex items-center gap-1.5 transition ${
                        filterTab === item.id
                          ? "bg-[var(--bg-surface)] text-[var(--text-primary)] shadow-xs"
                          : "text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                      }`}
                    >
                      <span>{item.label}</span>
                      <span className="text-[10px] tabular-nums opacity-70">{item.count}</span>
                    </button>
                  ))}
                </div>

                <div className="flex items-center gap-1.5 flex-1 min-w-[180px] max-w-[280px]">
                  <div className="fluent-input flex-1 h-8 px-2.5 flex items-center gap-1.5">
                    <Search className="w-3.5 h-3.5 text-[var(--text-tertiary)] shrink-0" />
                    <input
                      type="text"
                      value={search}
                      onChange={(e) => setSearch(e.target.value)}
                      placeholder={t.skins.searchPlaceholder}
                      className="flex-1 min-w-0 bg-transparent text-[12px] text-[var(--text-primary)] placeholder:text-[var(--text-tertiary)] focus:outline-none"
                    />
                  </div>

                  {detail.lanes.length > 0 && focusKey.kind !== "overview" && (
                    <button
                      onClick={() => setFocusKey({ kind: "overview" })}
                      title={t.skins.modeSimulated}
                      className="fluent-btn-secondary h-8 px-2.5 rounded-[6px] text-[11px] font-medium flex items-center gap-1 shrink-0"
                    >
                      <LayoutGrid className="w-3.5 h-3.5 text-[var(--accent)]" />
                    </button>
                  )}
                </div>
              </div>

              {/* Scrollable Cards Area */}
              <div className="flex-1 min-h-0 overflow-y-auto pr-1 space-y-5">
                {/* 1. Custom Files (Bombs, Notes, Judge, Lanecover, Keybeam, etc.) */}
                {showFiles && filteredFiles.length > 0 && (
                  <section className="space-y-2">
                    <div className="flex items-center gap-2 text-[11px] font-semibold uppercase tracking-[0.04em] text-[var(--text-tertiary)] px-0.5">
                      <ImageIcon className="w-3.5 h-3.5 text-[var(--accent)]" />
                      <span>
                        {t.skins.tabFiles} ({filteredFiles.length})
                      </span>
                    </div>

                    <div className="grid grid-cols-1 gap-2">
                      {filteredFiles.map((fdef) => {
                        const selected = fileValues[fdef.name] ?? fdef.defaultName ?? "";
                        const isFocused =
                          focusKey.kind === "file" && focusKey.name === fdef.name;
                        const choiceCount = fdef.choices.length;

                        return (
                          <div
                            key={fdef.name}
                            onClick={() => setFocusKey({ kind: "file", name: fdef.name })}
                            className={`surface-card px-3.5 py-2.5 cursor-pointer transition relative ${
                              isFocused
                                ? "ring-1 ring-[var(--accent)] border-[var(--accent)] bg-[var(--accent-soft)]/30"
                                : "hover:border-[var(--border-strong)]"
                            }`}
                          >
                            {isFocused && (
                              <span className="absolute left-0 top-2 bottom-2 w-[3px] rounded-r-full bg-[var(--accent)]" />
                            )}

                            <div className="flex flex-wrap items-center justify-between gap-2.5">
                              <div className="min-w-0 flex-1">
                                <div className="flex items-center gap-2">
                                  <span className="text-[13px] font-medium text-[var(--text-primary)] truncate">
                                    {fdef.name}
                                  </span>
                                  {isFocused && (
                                    <Badge tone="accent" className="py-0">
                                      <Eye className="w-3 h-3" />
                                    </Badge>
                                  )}
                                  <span className="text-[11px] text-[var(--text-tertiary)] tabular-nums shrink-0">
                                    {choiceCount} {t.skins.choicesUnit}
                                  </span>
                                </div>
                                <div className="text-[11px] font-mono text-[var(--text-tertiary)] truncate mt-0.5">
                                  {fdef.pattern}
                                </div>
                              </div>

                              <div
                                className="flex items-center gap-1 shrink-0"
                                onClick={(e) => e.stopPropagation()}
                              >
                                <button
                                  type="button"
                                  disabled={choiceCount <= 1}
                                  onClick={() => handleCycleFile(fdef, -1)}
                                  className="fluent-btn-secondary w-7 h-8 rounded-[6px] flex items-center justify-center disabled:opacity-35"
                                >
                                  <ChevronLeft className="w-3.5 h-3.5" />
                                </button>

                                <select
                                  value={selected}
                                  onFocus={() => setFocusKey({ kind: "file", name: fdef.name })}
                                  onChange={(e) => handleFileChange(fdef, e.target.value)}
                                  className="fluent-input h-8 px-2 text-[12px] w-[195px] truncate"
                                >
                                  <option value="Random">{t.skins.randomChoice}</option>
                                  {selected &&
                                    selected.toLowerCase() !== "random" &&
                                    !fdef.choices.some(
                                      (c) => c.fileName.toLowerCase() === selected.toLowerCase()
                                    ) && <option value={selected}>{selected}</option>}
                                  {fdef.choices.map((ch) => (
                                    <option key={ch.fileName} value={ch.fileName}>
                                      {ch.fileName}
                                    </option>
                                  ))}
                                </select>

                                <button
                                  type="button"
                                  disabled={choiceCount <= 1}
                                  onClick={() => handleCycleFile(fdef, 1)}
                                  className="fluent-btn-secondary w-7 h-8 rounded-[6px] flex items-center justify-center disabled:opacity-35"
                                >
                                  <ChevronRight className="w-3.5 h-3.5" />
                                </button>
                              </div>
                            </div>
                          </div>
                        );
                      })}
                    </div>
                  </section>
                )}

                {/* 2. Custom Offsets (Judge height, Note thickness, Bomb scale, Lane dim, etc.) */}
                {showOffsets && filteredOffsets.length > 0 && (
                  <section className="space-y-2">
                    <div className="flex items-center gap-2 text-[11px] font-semibold uppercase tracking-[0.04em] text-[var(--text-tertiary)] px-0.5">
                      <SlidersHorizontal className="w-3.5 h-3.5 text-[var(--accent)]" />
                      <span>
                        {t.skins.tabOffsets} ({filteredOffsets.length})
                      </span>
                    </div>

                    <div className="grid grid-cols-1 gap-2">
                      {filteredOffsets.map((odef) => {
                        const ov = offsetValues[odef.name] || emptyOffset(odef.name);
                        const isFocused =
                          focusKey.kind === "offset" &&
                          focusKey.id === odef.id &&
                          focusKey.name === odef.name;
                        const nonZero = isOffsetNonZero(ov);
                        const axes: Array<"x" | "y" | "w" | "h" | "r" | "a"> = [];
                        if (odef.x) axes.push("x");
                        if (odef.y) axes.push("y");
                        if (odef.w) axes.push("w");
                        if (odef.h) axes.push("h");
                        if (odef.r) axes.push("r");
                        if (odef.a) axes.push("a");

                        return (
                          <div
                            key={`${odef.id}-${odef.name}`}
                            onClick={() =>
                              setFocusKey({ kind: "offset", id: odef.id, name: odef.name })
                            }
                            className={`surface-card px-3.5 py-3 cursor-pointer transition relative ${
                              isFocused
                                ? "ring-1 ring-[var(--accent)] border-[var(--accent)] bg-[var(--accent-soft)]/30"
                                : "hover:border-[var(--border-strong)]"
                            }`}
                          >
                            {isFocused && (
                              <span className="absolute left-0 top-2 bottom-2 w-[3px] rounded-r-full bg-[var(--accent)]" />
                            )}

                            <div className="flex items-center justify-between gap-2 mb-2">
                              <div className="flex items-center gap-2 min-w-0">
                                <span className="text-[13px] font-medium text-[var(--text-primary)] truncate">
                                  {odef.name}
                                </span>
                                <span className="text-[10px] font-mono text-[var(--text-tertiary)] shrink-0">
                                  #{odef.id}
                                </span>
                                {nonZero && (
                                  <Badge tone="accent" className="font-mono text-[10px]">
                                    {formatOffsetSummary(ov, odef)}
                                  </Badge>
                                )}
                              </div>

                              <button
                                type="button"
                                disabled={!nonZero}
                                onClick={(e) => {
                                  e.stopPropagation();
                                  handleResetOffset(odef);
                                }}
                                className="fluent-btn-secondary h-6 px-2 rounded-[5px] text-[11px] flex items-center gap-1 disabled:opacity-35 shrink-0"
                              >
                                <RotateCcw className="w-3 h-3" />
                                {t.skins.resetOffset}
                              </button>
                            </div>

                            <div className="space-y-2" onClick={(e) => e.stopPropagation()}>
                              {axes.map((axis) => {
                                const cfg = axisConfig(axis, odef.name);
                                const val = ov[axis];
                                return (
                                  <div
                                    key={axis}
                                    className="flex items-center gap-2.5 text-[12px]"
                                  >
                                    <span className="w-10 text-[11px] font-mono font-semibold text-[var(--text-secondary)] shrink-0">
                                      {cfg.label}
                                    </span>
                                    <input
                                      type="range"
                                      min={cfg.min}
                                      max={cfg.max}
                                      step={cfg.step}
                                      value={Math.max(cfg.min, Math.min(cfg.max, val))}
                                      onFocus={() =>
                                        setFocusKey({
                                          kind: "offset",
                                          id: odef.id,
                                          name: odef.name,
                                        })
                                      }
                                      onChange={(e) =>
                                        handleOffsetAxisChange(
                                          odef,
                                          axis,
                                          Number(e.target.value)
                                        )
                                      }
                                      className="flex-1 accent-[var(--accent)] h-1.5 cursor-pointer"
                                    />
                                    <SignedIntInput
                                      value={val}
                                      onFocus={() =>
                                        setFocusKey({
                                          kind: "offset",
                                          id: odef.id,
                                          name: odef.name,
                                        })
                                      }
                                      onChange={(nextVal) =>
                                        handleOffsetAxisChange(odef, axis, nextVal)
                                      }
                                      className="fluent-input w-[72px] h-7 px-2 text-[12px] font-mono text-right tabular-nums"
                                    />
                                  </div>
                                );
                              })}
                            </div>
                          </div>
                        );
                      })}
                    </div>
                  </section>
                )}

                {/* 3. Custom Options (Play side, Graph, Skin modes, etc.) */}
                {showOptions && filteredOptions.length > 0 && (
                  <section className="space-y-2 pb-2">
                    <div className="flex items-center gap-2 text-[11px] font-semibold uppercase tracking-[0.04em] text-[var(--text-tertiary)] px-0.5">
                      <Settings2 className="w-3.5 h-3.5 text-[var(--accent)]" />
                      <span>
                        {t.skins.tabOptions} ({filteredOptions.length})
                      </span>
                    </div>

                    <div className="grid grid-cols-1 gap-2">
                      {filteredOptions.map((opt) => {
                        const val = optionValues[opt.name] ?? opt.defaultOption;
                        return (
                          <div
                            key={opt.name}
                            className="surface-card px-3.5 py-2.5 flex flex-wrap items-center justify-between gap-2.5"
                          >
                            <span className="text-[13px] font-medium text-[var(--text-primary)] min-w-0 flex-1 truncate">
                              {opt.name}
                            </span>

                            <select
                              value={val}
                              onChange={(e) =>
                                handleOptionChange(opt.name, Number(e.target.value))
                              }
                              className="fluent-input h-8 px-2.5 text-[12px] w-[220px] truncate shrink-0"
                            >
                              {opt.contents.map((label, idx) => {
                                const optId = opt.optionIds[idx];
                                return (
                                  <option key={`${optId}-${idx}`} value={optId}>
                                    {label}
                                  </option>
                                );
                              })}
                            </select>
                          </div>
                        );
                      })}
                    </div>
                  </section>
                )}

                {/* Empty search state */}
                {filteredFiles.length === 0 &&
                  filteredOffsets.length === 0 &&
                  filteredOptions.length === 0 && (
                    <div className="surface-card p-8 text-center text-[13px] text-[var(--text-tertiary)]">
                      <Sparkles className="w-5 h-5 mx-auto mb-2 opacity-60" />
                      {t.skins.clickToPreview}
                    </div>
                  )}
              </div>
            </div>

            {/* RIGHT PANE: Sticky Real-Time Part Previewer */}
            <div className="flex min-h-[420px] min-w-0 flex-col min-[960px]:min-h-0">
              <SkinPartPreview
                t={t}
                gameDir={instance.gameDir}
                detail={detail}
                target={livePreviewTarget}
                fileValues={fileValues}
                offsetValues={offsetValues}
                playerLiftPct={playerLiftPct}
              />
            </div>
          </div>
        )}
      </div>
    </div>
  );
};
