import React, { useEffect, useMemo, useRef, useState } from "react";
import {
  Play,
  Pause,
  Grid,
  Sparkles,
  Layers,
  Eye,
  Gauge,
  AlertCircle,
} from "lucide-react";
import { api } from "../api";
import type { Translations } from "../i18n";
import type {
  SkinCustomFileDef,
  SkinCustomOffsetDef,
  SkinDestDef,
  SkinDetailPayload,
  SkinOffsetValue,
  SkinSpriteDef,
} from "../types";

export type PreviewTarget =
  | { kind: "overview" }
  | { kind: "file"; fileDef: SkinCustomFileDef; selectedFile: string }
  | { kind: "offset"; offsetDef: SkinCustomOffsetDef; offsetVal: SkinOffsetValue };

interface Props {
  t: Translations;
  gameDir: string;
  detail: SkinDetailPayload;
  target: PreviewTarget;
  fileValues: Record<string, string>;
  offsetValues: Record<string, SkinOffsetValue>;
  playerLiftPct?: number;
}

const INT_MIN = -2147483648;
const JUDGE_LABELS = ["PGREAT", "GREAT", "GOOD", "BAD", "POOR", "MISS"];

// Module-level image cache so cycling bomb/note/judge files is 0ms instant
const imageCache = new Map<string, HTMLImageElement>();
const pendingImageLoads = new Map<string, Promise<HTMLImageElement | null>>();

async function loadLocalImage(
  gameDir: string,
  absOrRelPath: string
): Promise<HTMLImageElement | null> {
  if (!absOrRelPath) return null;
  const key = `${gameDir}::${absOrRelPath}`;
  const cached = imageCache.get(key);
  if (cached) return cached;

  const existingPromise = pendingImageLoads.get(key);
  if (existingPromise) return existingPromise;

  const p = (async () => {
    try {
      const dataUrl = await api.readSkinAsset(gameDir, absOrRelPath);
      const img = await new Promise<HTMLImageElement>((resolve, reject) => {
        const el = new Image();
        el.onload = () => resolve(el);
        el.onerror = reject;
        el.src = dataUrl;
      });
      imageCache.set(key, img);
      return img;
    } catch {
      return null;
    } finally {
      pendingImageLoads.delete(key);
    }
  })();

  pendingImageLoads.set(key, p);
  return p;
}

function normPat(p: string): string {
  let s = p.split("|")[0].replace(/\\/g, "/").trim().toLowerCase();
  while (s.startsWith("./")) s = s.slice(2);
  if (s.startsWith("lr2files/theme/")) s = "skin/" + s.slice(15);
  return s;
}

function fileStem(name: string): string {
  const dot = name.lastIndexOf(".");
  return dot > 0 ? name.slice(0, dot).toLowerCase() : name.toLowerCase();
}

function findChoiceByValue(
  choices: SkinCustomFileDef["choices"],
  selected: string
): SkinCustomFileDef["choices"][number] | undefined {
  if (!selected) return undefined;
  const low = selected.toLowerCase();
  const exact = choices.find((c) => c.fileName.toLowerCase() === low);
  if (exact) return exact;
  const stem = fileStem(selected);
  return choices.find((c) => fileStem(c.fileName) === stem);
}

function sourceMatchesCustomFile(srcPattern: string, cfPattern: string): boolean {
  const sp = normPat(srcPattern);
  const cp = normPat(cfPattern);
  if (!sp || !cp) return false;
  if (sp === cp || cp.endsWith("/" + sp) || sp.endsWith("/" + cp)) return true;
  // Match same wildcard directory even when extension differs (e.g. LR2 *.tga vs *.png)
  const spStar = sp.indexOf("*");
  const cpStar = cp.indexOf("*");
  if (spStar > 0 && cpStar > 0) {
    const spDir = sp.slice(0, sp.lastIndexOf("/", spStar) + 1);
    const cpDir = cp.slice(0, cp.lastIndexOf("/", cpStar) + 1);
    if (spDir && cpDir && (spDir === cpDir || cpDir.endsWith("/" + spDir) || spDir.endsWith("/" + cpDir))) {
      return true;
    }
  }
  if (cpStar > 0) {
    const prefix = cp.slice(0, cpStar);
    if (sp.includes(prefix)) return true;
  }
  return false;
}

function resolveKeyframe(dest: SkinDestDef | undefined, elapsedMs: number) {
  if (!dest || dest.keyframes.length === 0) {
    return { x: 0, y: 0, w: 0, h: 0, a: 255, r: 255, g: 255, b: 255, angle: 0 };
  }
  // Fill inherited INT_MIN fields forward
  const resolved = dest.keyframes.map((k, idx) => ({ ...k, _idx: idx }));
  let lx = 0,
    ly = 0,
    lw = 0,
    lh = 0,
    la = 255,
    lr = 255,
    lg = 255,
    lb = 255,
    lang = 0;
  for (const k of resolved) {
    if (k.x !== INT_MIN) lx = k.x;
    else k.x = lx;
    if (k.y !== INT_MIN) ly = k.y;
    else k.y = ly;
    if (k.w !== INT_MIN) lw = k.w;
    else k.w = lw;
    if (k.h !== INT_MIN) lh = k.h;
    else k.h = lh;
    if (k.a !== INT_MIN) la = k.a;
    else k.a = la;
    if (k.r !== INT_MIN) lr = k.r;
    else k.r = lr;
    if (k.g !== INT_MIN) lg = k.g;
    else k.g = lg;
    if (k.b !== INT_MIN) lb = k.b;
    else k.b = lb;
    if (k.angle !== INT_MIN) lang = k.angle;
    else k.angle = lang;
  }

  if (resolved.length === 1) return resolved[0];
  const maxTime = resolved[resolved.length - 1].time;
  if (maxTime <= 0) return resolved[0];

  const t = elapsedMs % Math.max(1, maxTime);
  for (let i = 0; i < resolved.length - 1; i++) {
    const a = resolved[i];
    const b = resolved[i + 1];
    if (t >= a.time && t <= b.time) {
      const span = Math.max(1, b.time - a.time);
      const frac = (t - a.time) / span;
      return {
        x: a.x + (b.x - a.x) * frac,
        y: a.y + (b.y - a.y) * frac,
        w: a.w + (b.w - a.w) * frac,
        h: a.h + (b.h - a.h) * frac,
        a: a.a + (b.a - a.a) * frac,
        r: a.r + (b.r - a.r) * frac,
        g: a.g + (b.g - a.g) * frac,
        b: a.b + (b.b - a.b) * frac,
        angle: a.angle + (b.angle - a.angle) * frac,
      };
    }
  }
  return resolved[0];
}

function drawSpriteFrame(
  ctx: CanvasRenderingContext2D,
  img: HTMLImageElement,
  sprite: SkinSpriteDef,
  frameIdx: number,
  dx: number,
  dy: number,
  dw: number,
  dh: number,
  blend = 0,
  alpha = 1
) {
  const srcW = sprite.w <= 0 ? img.naturalWidth : sprite.w;
  const srcH = sprite.h <= 0 ? img.naturalHeight : sprite.h;
  const divx = Math.max(1, sprite.divx);
  const divy = Math.max(1, sprite.divy);
  const totalFrames = divx * divy;
  const f = ((frameIdx % totalFrames) + totalFrames) % totalFrames;
  const col = f % divx;
  const row = Math.floor(f / divx);
  const fw = srcW / divx;
  const fh = srcH / divy;
  const sx = Math.max(0, sprite.x) + col * fw;
  const sy = Math.max(0, sprite.y) + row * fh;

  ctx.save();
  ctx.globalAlpha = Math.max(0, Math.min(1, alpha));
  if (blend === 2) {
    ctx.globalCompositeOperation = "lighter";
  }
  // Prevent vertical/horizontal texture bleed when stretching 1-2px animated strips (e.g. LR2 LN bodies)
  if (fh <= 2 || fw <= 2) {
    ctx.imageSmoothingEnabled = false;
  }
  ctx.drawImage(img, sx, sy, fw, fh, dx, dy, dw, dh);
  ctx.restore();
}

function detectFilePartKind(
  fileDef: SkinCustomFileDef,
  matchedSprites: SkinSpriteDef[],
  detail: SkinDetailPayload
): "bomb" | "notes" | "judge" | "keybeam" | "lanecover" | "lift" | "fullcombo" | "sprite" {
  const hint = `${fileDef.name} ${fileDef.pattern}`.toLowerCase();
  const spriteIds = new Set(matchedSprites.map((s) => s.id));

  // Strong AST signals first
  if (detail.lanes.some((l) => spriteIds.has(l.noteId) || spriteIds.has(l.lnBodyId))) {
    return "notes";
  }
  if (
    detail.judges.some(
      (j) =>
        j.images.some((im) => spriteIds.has(im.id)) ||
        j.numbers.some((nm) => spriteIds.has(nm.id))
    )
  ) {
    return "judge";
  }
  if (matchedSprites.some((s) => s.kind === "lift")) return "lift";
  if (matchedSprites.some((s) => s.kind === "hidden")) return "lanecover";
  if (matchedSprites.some((s) => s.timerId >= 50 && s.timerId <= 89)) return "bomb";
  if (matchedSprites.some((s) => s.timerId >= 100 && s.timerId <= 119)) return "keybeam";

  // Keyword heuristics for custom/LR2 skins
  if (/bomb|ボム|炸弹|爆炸|explosion/.test(hint)) return "bomb";
  if (/note|ノーツ|音符|键/.test(hint)) return "notes";
  if (/judge(?!line)|判定文字|判定(?!ライン|タイミング)/.test(hint)) return "judge";
  if (/keybeam|laser|ビーム|激光|光束/.test(hint)) return "keybeam";
  if (/lanecover|レーンカバー|挡板|cover/.test(hint)) return "lanecover";
  if (/lift|リフト|底挡/.test(hint)) return "lift";
  if (/fullcombo|フルコン|\bfc\b/.test(hint)) return "fullcombo";
  return "sprite";
}

export const SkinPartPreview: React.FC<Props> = ({
  t,
  gameDir,
  detail,
  target,
  fileValues,
  offsetValues,
  playerLiftPct = 0,
}) => {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const [playing, setPlaying] = useState(true);
  const [speed, setSpeed] = useState(1);
  const [rawSheetMode, setRawSheetMode] = useState(false);
  const [showGrid, setShowGrid] = useState(true);
  const [judgeGrade, setJudgeGrade] = useState(0); // 0=PGREAT, 1=GREAT, 2=GOOD, 3=BAD, 4=POOR
  const [coverPercent, setCoverPercent] = useState(32);
  const [applyLift, setApplyLift] = useState(playerLiftPct > 0);
  const [showLn, setShowLn] = useState(true);
  const [selectedVariantIdx, setSelectedVariantIdx] = useState(0);
  const [manualFrame, setManualFrame] = useState(0);
  const [liveFrameHud, setLiveFrameHud] = useState({ frame: 0, total: 1, cycle: 0 });

  useEffect(() => {
    setApplyLift(playerLiftPct > 0);
  }, [playerLiftPct]);

  // Loaded image map: srcId (or "__direct__") -> HTMLImageElement
  const [loadedImgs, setLoadedImgs] = useState<Record<string, HTMLImageElement | null>>({});
  const [assetError, setAssetError] = useState<string | null>(null);

  const spriteById = useMemo(() => {
    const m = new Map<string, SkinSpriteDef>();
    for (const s of detail.sprites) m.set(s.id, s);
    return m;
  }, [detail.sprites]);

  const destById = useMemo(() => {
    const m = new Map<string, SkinDestDef[]>();
    for (const d of detail.destinations) {
      const list = m.get(d.id) || [];
      list.push(d);
      m.set(d.id, list);
    }
    return m;
  }, [detail.destinations]);

  // Resolve current effective file path for any source
  const resolveEffectiveSourcePath = async (srcId: string): Promise<string> => {
    const src = detail.sources.find((s) => s.id === srcId);
    if (!src) return "";
    // Check if any CustomFile matches this source and has a user-selected value
    for (const cf of detail.files) {
      if (sourceMatchesCustomFile(src.pattern, cf.pattern)) {
        const chosen = fileValues[cf.name] || cf.defaultName;
        if (chosen && chosen.toLowerCase() !== "random") {
          const override = await api.resolveSkinSourceOverride(
            gameDir,
            detail.header.path,
            src.pattern,
            cf.pattern,
            chosen
          );
          if (override) return override;
          const choice = findChoiceByValue(cf.choices, chosen);
          if (choice) return choice.absPath;
        } else if (cf.choices.length > 0) {
          return cf.choices[0].absPath;
        }
      }
    }
    return src.resolvedPath || "";
  };

  // Determine matched sources, sprites, and preview mode for the current target
  const previewAnalysis = useMemo(() => {
    if (target.kind === "file") {
      const matchedSources = detail.sources.filter((s) =>
        sourceMatchesCustomFile(s.pattern, target.fileDef.pattern)
      );
      const srcIds = new Set(matchedSources.map((s) => s.id));
      const matchedSprites = detail.sprites.filter((sp) => srcIds.has(sp.srcId));

      // Deduplicate animation variants by (x, y, w, h, divx, divy, cycle)
      const uniqueVariants: Array<{
        label: string;
        sprite: SkinSpriteDef;
        dest?: SkinDestDef;
      }> = [];
      const seenKeys = new Set<string>();
      for (const sp of matchedSprites) {
        if (sp.w === -1 && sp.h === -1 && matchedSprites.some((o) => o.w > 0 && o.divx * o.divy > 1)) {
          continue; // skip dummy full-sheet reference sprite if real sliced sprites exist
        }
        const sig = `${sp.srcId}:${sp.x}:${sp.y}:${sp.w}:${sp.h}:${sp.divx}x${sp.divy}:${sp.cycle}`;
        if (seenKeys.has(sig)) continue;
        seenKeys.add(sig);
        const dest = destById.get(sp.id)?.[0];
        uniqueVariants.push({
          label: sp.id,
          sprite: sp,
          dest,
        });
      }

      const partKind = detectFilePartKind(target.fileDef, matchedSprites, detail);
      return {
        partKind,
        matchedSources,
        matchedSprites,
        variants: uniqueVariants,
      };
    }

    if (target.kind === "offset") {
      const oid = target.offsetDef.id;
      const hint = target.offsetDef.name.toLowerCase();
      const isJudge =
        oid === 32 ||
        oid === 33 ||
        detail.judges.some(
          (j) =>
            j.images.some((im) => im.offsetIds.includes(oid)) ||
            j.numbers.some((nm) => nm.offsetIds.includes(oid))
        ) ||
        /judge|判定文字|判定/.test(hint);
      const isNotes =
        oid === 30 ||
        detail.noteOffsetIds.includes(oid) ||
        /note|ノーツ|音符/.test(hint);
      const isBomb = /bomb|ボム|炸弹/.test(hint);
      const affectedDests = detail.destinations.filter((d) =>
        d.offsetIds.includes(oid)
      );
      return {
        partKind: isJudge
          ? ("offset_judge" as const)
          : isNotes
          ? ("offset_notes" as const)
          : isBomb
          ? ("offset_bomb" as const)
          : ("offset_generic" as const),
        matchedSources: [],
        matchedSprites: [],
        variants: [],
        affectedDests,
      };
    }

    return {
      partKind: "overview" as const,
      matchedSources: [],
      matchedSprites: [],
      variants: [],
    };
  }, [target, detail, destById]);

  // Reset variant selector when target changes
  useEffect(() => {
    setSelectedVariantIdx(0);
    setManualFrame(0);
  }, [
    target.kind,
    target.kind === "file" ? target.fileDef.name : "",
    target.kind === "offset" ? target.offsetDef.id : 0,
  ]);

  // Load images needed for the active preview target
  useEffect(() => {
    let cancelled = false;
    setAssetError(null);

    const loadNeeded = async () => {
      const next: Record<string, HTMLImageElement | null> = {};

      // 1. Direct file choice for file target
      if (target.kind === "file") {
        let directPath = "";
        const sel = target.selectedFile;
        if (sel && sel.toLowerCase() !== "random") {
          const found = findChoiceByValue(target.fileDef.choices, sel);
          if (found) directPath = found.absPath;
        }
        if (!directPath && target.fileDef.choices.length > 0) {
          directPath = target.fileDef.choices[0].absPath;
        }

        if (directPath) {
          const img = await loadLocalImage(gameDir, directPath);
          next["__direct__"] = img;
          if (!img) {
            setAssetError(directPath);
          }
        }

        for (const src of previewAnalysis.matchedSources) {
          let p = "";
          if (sel && sel.toLowerCase() !== "random") {
            const ov = await api.resolveSkinSourceOverride(
              gameDir,
              detail.header.path,
              src.pattern,
              target.fileDef.pattern,
              sel
            );
            if (ov) p = ov;
          }
          if (!p) p = directPath || src.resolvedPath;
          if (p) {
            next[src.id] = await loadLocalImage(gameDir, p);
          }
        }
      }

      // 2. Also load judge & note (including LN start/body/end) & bomb sources for playfield / offset previews
      const extraSrcIds = new Set<string>();
      for (const l of detail.lanes) {
        for (const sid of [l.noteId, l.lnStartId, l.lnBodyId, l.lnEndId]) {
          const sp = spriteById.get(sid);
          if (sp) extraSrcIds.add(sp.srcId);
        }
      }
      for (const j of detail.judges) {
        for (const d of j.images) {
          const sp = spriteById.get(d.id);
          if (sp) extraSrcIds.add(sp.srcId);
        }
        for (const d of j.numbers) {
          const sp = spriteById.get(d.id);
          if (sp) extraSrcIds.add(sp.srcId);
        }
      }
      if (previewAnalysis.partKind === "offset_bomb") {
        for (const sp of detail.sprites) {
          if (sp.timerId >= 50 && sp.timerId <= 59) {
            extraSrcIds.add(sp.srcId);
            break;
          }
        }
      }

      for (const sid of extraSrcIds) {
        if (next[sid]) continue;
        const p = await resolveEffectiveSourcePath(sid);
        if (p) {
          next[sid] = await loadLocalImage(gameDir, p);
        }
      }

      if (!cancelled) {
        setLoadedImgs(next);
      }
    };

    loadNeeded();
    return () => {
      cancelled = true;
    };
  }, [target, detail, fileValues, gameDir, previewAnalysis.matchedSources, previewAnalysis.partKind, spriteById]);

  // Compute playfield bounding box from lanes[] (or sensible 7K fallback)
  const playfieldBounds = useMemo(() => {
    const validLanes = detail.lanes.filter((l) => l.w > 0 && l.h > 0);
    if (validLanes.length === 0) {
      return {
        lanes: [
          { index: 0, x: 100, y: 200, w: 80, h: 800, noteId: "", lnStartId: "", lnBodyId: "", lnEndId: "", mineId: "" },
          { index: 1, x: 180, y: 200, w: 60, h: 800, noteId: "", lnStartId: "", lnBodyId: "", lnEndId: "", mineId: "" },
          { index: 2, x: 240, y: 200, w: 50, h: 800, noteId: "", lnStartId: "", lnBodyId: "", lnEndId: "", mineId: "" },
          { index: 3, x: 290, y: 200, w: 60, h: 800, noteId: "", lnStartId: "", lnBodyId: "", lnEndId: "", mineId: "" },
          { index: 4, x: 350, y: 200, w: 50, h: 800, noteId: "", lnStartId: "", lnBodyId: "", lnEndId: "", mineId: "" },
          { index: 5, x: 400, y: 200, w: 60, h: 800, noteId: "", lnStartId: "", lnBodyId: "", lnEndId: "", mineId: "" },
          { index: 6, x: 460, y: 200, w: 50, h: 800, noteId: "", lnStartId: "", lnBodyId: "", lnEndId: "", mineId: "" },
          { index: 7, x: 510, y: 200, w: 60, h: 800, noteId: "", lnStartId: "", lnBodyId: "", lnEndId: "", mineId: "" },
        ],
        minX: 100,
        maxX: 570,
        judgeY: 200,
        topY: 1000,
        width: 470,
        height: 800,
        isSynthetic: true,
      };
    }
    const minX = Math.min(...validLanes.map((l) => l.x));
    const maxX = Math.max(...validLanes.map((l) => l.x + l.w));
    const judgeY = Math.min(...validLanes.map((l) => l.y));
    const topY = Math.max(...validLanes.map((l) => l.y + l.h));
    return {
      lanes: validLanes,
      minX,
      maxX,
      judgeY,
      topY,
      width: Math.max(1, maxX - minX),
      height: Math.max(1, topY - judgeY),
      isSynthetic: false,
    };
  }, [detail.lanes]);

  // Helper: find live offset value by ID
  const getOffsetById = (id: number): SkinOffsetValue => {
    const def = detail.offsets.find((o) => o.id === id);
    if (!def) return { name: "", x: 0, y: 0, w: 0, h: 0, r: 0, a: 0 };
    return (
      offsetValues[def.name] || { name: def.name, x: 0, y: 0, w: 0, h: 0, r: 0, a: 0 }
    );
  };

  const activeVariant =
    previewAnalysis.variants[
      Math.min(selectedVariantIdx, Math.max(0, previewAnalysis.variants.length - 1))
    ];

  // Main 60fps Canvas Render Loop
  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;

    let rafId = 0;
    const startTs = performance.now();
    let lastHudUpdate = 0;

    const drawCheckerOrDarkBg = (W: number, H: number, darkStage = true) => {
      if (darkStage) {
        ctx.fillStyle = "#0e1118";
        ctx.fillRect(0, 0, W, H);
        // Subtle technical dot grid
        ctx.fillStyle = "rgba(255,255,255,0.04)";
        for (let gx = 16; gx < W; gx += 24) {
          for (let gy = 16; gy < H; gy += 24) {
            ctx.fillRect(gx, gy, 1.5, 1.5);
          }
        }
      } else {
        const sz = 14;
        for (let y = 0; y < H; y += sz) {
          for (let x = 0; x < W; x += sz) {
            ctx.fillStyle = ((x / sz + y / sz) | 0) % 2 === 0 ? "#1b202b" : "#141822";
            ctx.fillRect(x, y, sz, sz);
          }
        }
      }
    };

    const drawPlayfieldStage = (
      W: number,
      H: number,
      elapsed: number,
      opts: {
        scrollNotes?: boolean;
        showJudge?: boolean;
        judgeGradeIdx?: number;
        highlightJudgeOffset?: SkinOffsetValue;
        notesOffsetH?: number;
        coverImg?: HTMLImageElement | null;
        coverKind?: "lanecover" | "lift";
        coverPct?: number;
        keybeamImg?: HTMLImageElement | null;
        keybeamSprite?: SkinSpriteDef;
        laneAlphaDim?: number;
        judgeLineOffsetH?: number;
      }
    ) => {
      drawCheckerOrDarkBg(W, H, true);
      const pf = playfieldBounds;
      const screenH = Math.max(detail.canvasH || 1080, pf.topY);
      const padLeft = 20;
      const padRight = opts.showJudge ? 112 : 24;
      const padTop = 18;
      const padBot = 20;
      const scaleX = (W - padLeft - padRight) / pf.width;
      const scaleY = (H - padTop - padBot) / screenH;
      const scale = Math.min(scaleX, scaleY);

      const drawW = pf.width * scale;
      const screenDrawH = screenH * scale;
      const originX = padLeft + Math.max(0, (W - padLeft - padRight - drawW) / 2);
      const screenTopY = (H - screenDrawH) / 2;
      const screenBotY = screenTopY + screenDrawH;

      // Lift simulation (only active when user enabled lift toggle & not editing lift cover directly)
      const liftPx =
        applyLift && playerLiftPct > 0 && opts.coverKind !== "lift"
          ? Math.round((playerLiftPct / 100) * pf.height)
          : 0;
      const effJudgeY = pf.judgeY + liftPx;

      // Convert skin coordinate (x, y from bottom-left, 0..screenH) -> preview canvas coords
      const toScreenX = (sx: number) => originX + (sx - pf.minX) * scale;
      const toScreenY = (sy: number) => screenBotY - sy * scale;

      const laneTopScreenY = toScreenY(pf.topY);
      const judgeScreenY = toScreenY(effJudgeY);
      const baseJudgeScreenY = toScreenY(pf.judgeY);
      const laneDrawH = Math.max(1, judgeScreenY - laneTopScreenY);

      // Full vertical screen column backdrop (shows both active playfield AND below-judgeline deck)
      ctx.fillStyle = "#080a10";
      ctx.fillRect(originX - 2, screenTopY, drawW + 4, screenDrawH);

      // Subtle below-judgeline key deck / lift area
      if (screenBotY > judgeScreenY) {
        ctx.fillStyle = "rgba(15, 23, 42, 0.55)";
        ctx.fillRect(originX, judgeScreenY, drawW, screenBotY - judgeScreenY);
        if (liftPx > 0 && baseJudgeScreenY > judgeScreenY) {
          ctx.fillStyle = "rgba(56, 189, 248, 0.08)";
          ctx.fillRect(originX, judgeScreenY, drawW, baseJudgeScreenY - judgeScreenY);
          ctx.save();
          ctx.fillStyle = "rgba(125, 211, 252, 0.55)";
          ctx.font = '600 10px "Cascadia Code", Consolas, monospace';
          ctx.textAlign = "center";
          ctx.textBaseline = "middle";
          ctx.fillText(
            `LIFT ${Math.round(playerLiftPct)}%`,
            originX + drawW / 2,
            (judgeScreenY + baseJudgeScreenY) / 2
          );
          ctx.restore();
        }
      }

      // Outer screen column frame
      ctx.strokeStyle = "rgba(255,255,255,0.16)";
      ctx.lineWidth = 1.25;
      ctx.strokeRect(originX - 2, screenTopY, drawW + 4, screenDrawH);

      // Draw individual lanes inside active playfield (laneTopScreenY .. judgeScreenY)
      const sortedLanes = [...pf.lanes].sort((a, b) => a.x - b.x);
      const widths = sortedLanes.map((l) => l.w).sort((a, b) => a - b);
      const medianW = widths[Math.floor(widths.length / 2)] || 50;

      sortedLanes.forEach((lane, i) => {
        const lx = toScreenX(lane.x);
        const lw = lane.w * scale;
        const isScratch =
          sortedLanes.length === 8
            ? lane.w > medianW * 1.18 || (i === 0 && sortedLanes[0].w >= sortedLanes[1]?.w)
            : false;
        const isBlue = !isScratch && i % 2 === 0;
        ctx.fillStyle = isScratch
          ? "rgba(244, 63, 94, 0.09)"
          : isBlue
          ? "rgba(56, 189, 248, 0.07)"
          : "rgba(255, 255, 255, 0.035)";
        ctx.fillRect(lx, laneTopScreenY, lw, laneDrawH);
        ctx.strokeStyle = "rgba(255,255,255,0.09)";
        ctx.lineWidth = 1;
        ctx.beginPath();
        ctx.moveTo(lx, laneTopScreenY);
        ctx.lineTo(lx, judgeScreenY);
        ctx.stroke();
      });

      // Lane dim overlay (for lane brightness offset preview)
      if (opts.laneAlphaDim && opts.laneAlphaDim > 0) {
        ctx.fillStyle = `rgba(0,0,0,${Math.min(1, opts.laneAlphaDim / 255)})`;
        ctx.fillRect(originX, laneTopScreenY, drawW, laneDrawH);
      }

      // === CLIP EVERYTHING INSIDE PLAYFIELD (no notes/LNs/beams/covers can overflow!) ===
      ctx.save();
      ctx.beginPath();
      ctx.rect(originX, laneTopScreenY, drawW, laneDrawH);
      ctx.clip();

      // Measure lines
      ctx.strokeStyle = "rgba(255,255,255,0.14)";
      ctx.lineWidth = 1;
      for (let m = 1; m <= 3; m++) {
        const my = judgeScreenY - (laneDrawH * m) / 4;
        ctx.beginPath();
        ctx.moveTo(originX, my);
        ctx.lineTo(originX + drawW, my);
        ctx.stroke();
      }

      // Keybeam pulse (when previewing keybeam)
      if (opts.keybeamImg && opts.keybeamSprite) {
        const activeLane = Math.floor((elapsed / 260) % sortedLanes.length);
        const pulsePhase = (elapsed % 260) / 260;
        const beamAlpha = Math.max(0, 1 - pulsePhase * 1.15);
        const lane = sortedLanes[activeLane];
        if (lane && beamAlpha > 0.02) {
          const lx = toScreenX(lane.x);
          const lw = lane.w * scale;
          const beamH = laneDrawH * 0.48;
          drawSpriteFrame(
            ctx,
            opts.keybeamImg,
            opts.keybeamSprite,
            0,
            lx,
            judgeScreenY - beamH,
            lw,
            beamH,
            2,
            beamAlpha
          );
        }
      }

      // Notes scrolling or static reference
      const noteOffsetH =
        opts.notesOffsetH !== undefined
          ? opts.notesOffsetH
          : detail.noteOffsetIds.includes(30)
          ? getOffsetById(30).h
          : 0;
      const samplePattern = [
        { lane: 0, phase: 0.14, ln: false },
        { lane: 1, phase: 0.28, ln: false },
        { lane: 3, phase: 0.28, ln: false },
        { lane: 2, phase: 0.44, ln: true, lnLen: 0.22 },
        { lane: 5, phase: 0.56, ln: false },
        { lane: 4, phase: 0.68, ln: false },
        { lane: 6, phase: 0.78, ln: false },
        { lane: 7, phase: 0.18, ln: true, lnLen: 0.19 },
      ];
      const scrollShift = opts.scrollNotes ? (elapsed * 0.00055) % 1 : 0;

      for (const note of samplePattern) {
        const lane = sortedLanes[note.lane % sortedLanes.length];
        if (!lane) continue;
        const p = (note.phase - scrollShift + 1) % 1;
        const lx = toScreenX(lane.x);
        const lw = lane.w * scale;
        const ny = judgeScreenY - p * laneDrawH;

        const noteSp = spriteById.get(lane.noteId);
        const noteImg = noteSp
          ? loadedImgs[noteSp.srcId] || loadedImgs["__direct__"]
          : loadedImgs["__direct__"];

        const baseNoteH =
          lane.noteH && lane.noteH > 0
            ? lane.noteH
            : noteSp && noteSp.h > 0
            ? noteSp.h / Math.max(1, noteSp.divy)
            : Math.round(screenH * 0.028);
        const drawNoteH = Math.max(4, (baseNoteH + noteOffsetH) * scale);

        const isLn = Boolean(note.ln && showLn && note.lnLen);
        if (isLn && note.lnLen) {
          const capH = drawNoteH;
          const lnSpan = Math.max(capH * 2.8, note.lnLen * laneDrawH);
          const lnbSp = spriteById.get(lane.lnBodyId);
          const lnbImg = lnbSp ? loadedImgs[lnbSp.srcId] || noteImg : null;
          const lnsSp = spriteById.get(lane.lnStartId) || noteSp;
          const lnsImg = lnsSp ? loadedImgs[lnsSp.srcId] || noteImg : noteImg;
          const lneSp = spriteById.get(lane.lnEndId) || noteSp;
          const lneImg = lneSp ? loadedImgs[lneSp.srcId] || noteImg : noteImg;

          // Exact beatoraja LaneRenderer.drawLongNote geometry (Canvas Y-down, integer seams, ZERO cap/body overlap):
          //   Top cap (lnEnd):      [yTopCap,   yBodyTop]  height = capH
          //   Body (lnBody):        [yBodyTop,  yBotCap ]  height = lnSpan - capH
          //   Bottom cap (lnStart): [yBotCap,   yBottom ]  height = capH
          const yBottom = Math.round(ny);
          const yBotCap = Math.round(ny - capH);
          const yBodyTop = Math.round(ny - lnSpan);
          const yTopCap = Math.round(ny - lnSpan - capH);
          const bodyH = Math.max(2, yBotCap - yBodyTop);
          const topCapH = Math.max(2, yBodyTop - yTopCap);
          const botCapH = Math.max(2, yBottom - yBotCap);

          if (lnbSp && lnbImg) {
            const bTotal = Math.max(1, lnbSp.divx * lnbSp.divy);
            const bFrame =
              lnbSp.cycle > 0
                ? Math.floor(((elapsed % lnbSp.cycle) / lnbSp.cycle) * bTotal)
                : 0;
            drawSpriteFrame(ctx, lnbImg, lnbSp, bFrame, lx, yBodyTop, lw, bodyH, 0, 0.98);
          } else {
            ctx.fillStyle = "rgba(56, 189, 248, 0.35)";
            ctx.fillRect(lx + 2, yBodyTop, lw - 4, bodyH);
          }

          // Top cap (LN End)
          if (lneSp && lneImg) {
            const eTotal = Math.max(1, lneSp.divx * lneSp.divy);
            const eFrame =
              lneSp.cycle > 0
                ? Math.floor(((elapsed % lneSp.cycle) / lneSp.cycle) * eTotal)
                : 0;
            drawSpriteFrame(ctx, lneImg, lneSp, eFrame, lx, yTopCap, lw, topCapH, 0, 1);
          }
          // Bottom cap (LN Start)
          if (lnsSp && lnsImg) {
            const sTotal = Math.max(1, lnsSp.divx * lnsSp.divy);
            const sFrame =
              lnsSp.cycle > 0
                ? Math.floor(((elapsed % lnsSp.cycle) / lnsSp.cycle) * sTotal)
                : 0;
            drawSpriteFrame(ctx, lnsImg, lnsSp, sFrame, lx, yBotCap, lw, botCapH, 0, 1);
          } else {
            ctx.fillStyle = "#38bdf8";
            ctx.fillRect(lx + 1, yBotCap, lw - 2, botCapH);
          }
        } else if (noteSp && noteImg) {
          const nTotal = Math.max(1, noteSp.divx * noteSp.divy);
          const frame =
            noteSp.cycle > 0
              ? Math.floor(((elapsed % noteSp.cycle) / noteSp.cycle) * nTotal)
              : 0;
          drawSpriteFrame(ctx, noteImg, noteSp, frame, lx, ny - drawNoteH, lw, drawNoteH, 0, 1);
        } else {
          // Crisp fallback note bars when inspecting a skin without note images loaded
          const isScratch = sortedLanes.length === 8 && lane.w > medianW * 1.18;
          const isBlue = !isScratch && note.lane % 2 === 0;
          ctx.fillStyle = isScratch ? "#f43f5e" : isBlue ? "#38bdf8" : "#f8fafc";
          ctx.fillRect(lx + 1, ny - drawNoteH, lw - 2, drawNoteH);
        }
      }

      // Lane cover / Lift overlay (clipped neatly to playfield)
      if (opts.coverImg && opts.coverPct !== undefined) {
        const covH = (laneDrawH * opts.coverPct) / 100;
        if (opts.coverKind === "lift") {
          ctx.drawImage(opts.coverImg, originX, judgeScreenY - covH, drawW, covH);
        } else {
          ctx.drawImage(opts.coverImg, originX, laneTopScreenY, drawW, covH);
        }
      }

      ctx.restore(); // End playfield clip

      // Judgement line
      const jlH = Math.max(3, (12 + (opts.judgeLineOffsetH ?? 0)) * scale);
      ctx.fillStyle = "#ef4444";
      ctx.fillRect(originX, judgeScreenY - jlH / 2, drawW, jlH);

      // Judge Text (PGREAT / GREAT / GOOD / BAD / POOR) + Combo Numbers with exact SkinJudge math & Height Ruler!
      if (opts.showJudge) {
        const gradeIdx = opts.judgeGradeIdx ?? 0;
        const judgeGroup = detail.judges[0];
        const jDest = judgeGroup?.images[gradeIdx] || judgeGroup?.images[0];
        const jSprite = jDest ? spriteById.get(jDest.id) : undefined;
        const jImg = jSprite
          ? loadedImgs[jSprite.srcId] || loadedImgs["__direct__"]
          : loadedImgs["__direct__"];

        // Combo number definition (in BMS, PGREAT / GREAT / GOOD show combo; BAD / POOR reset combo)
        const showCombo = gradeIdx <= 2;
        const nDest = showCombo
          ? judgeGroup?.numbers[gradeIdx] || judgeGroup?.numbers[0]
          : undefined;
        const nSprite = nDest ? spriteById.get(nDest.id) : undefined;
        const nImg = nSprite
          ? loadedImgs[nSprite.srcId] || loadedImgs["__direct__"]
          : null;

        const baseKf = resolveKeyframe(jDest, 0);
        const numKf = resolveKeyframe(nDest, 0);
        const jOff = opts.highlightJudgeOffset ?? getOffsetById(32);

        const baseX = baseKf.w > 0 ? baseKf.x : pf.minX + pf.width * 0.22;
        const baseY = baseKf.h > 0 ? baseKf.y : pf.judgeY + Math.round(pf.height * 0.2);
        const baseW = baseKf.w > 0 ? baseKf.w : Math.round(pf.width * 0.45);
        const baseH = baseKf.h > 0 ? baseKf.h : Math.round(screenH * 0.075);
        const judgeMovesWithLift = !jDest || jDest.offsetIds.includes(3);
        const judgeLiftShift = judgeMovesWithLift ? liftPx : 0;

        // Sample 3-digit combo ("573") layout for exact SkinJudge.shift centering
        const comboDigits = [5, 7, 3];
        const hasComboGeom = Boolean(showCombo && nDest && (numKf.w > 0 || (nSprite && nSprite.w > 0)));
        const baseDigitW = hasComboGeom
          ? numKf.w > 0
            ? numKf.w
            : (nSprite?.w || 180) / Math.max(1, nSprite?.divx || 10)
          : 0;
        const baseDigitH = hasComboGeom
          ? numKf.h > 0
            ? numKf.h
            : baseH
          : 0;
        const digitSpace = nSprite?.space ?? 0;

        // Exact beatoraja SkinObject.prepareRegion math:
        // region.x += off.x - off.w / 2; region.y += off.y - off.h / 2;
        // region.width += off.w; region.height += off.h;
        const adjW = Math.max(12, baseW + jOff.w);
        const adjH = Math.max(10, baseH + jOff.h);
        const widthRatio = adjW / Math.max(1, baseW);
        const heightRatio = adjH / Math.max(1, baseH);

        const adjDigitW = baseDigitW * widthRatio;
        const adjDigitH = baseDigitH * heightRatio;
        const comboTotalW = hasComboGeom
          ? comboDigits.length * adjDigitW + Math.max(0, comboDigits.length - 1) * digitSpace
          : 0;
        const baseComboTotalW = hasComboGeom
          ? comboDigits.length * baseDigitW + Math.max(0, comboDigits.length - 1) * digitSpace
          : 0;

        // SkinJudge.shift shifts judge left by -comboLength / 2 so "GREAT 573" stays centered!
        const shiftActive = Boolean(judgeGroup?.shift && hasComboGeom);
        const baseShiftX = shiftActive ? -baseComboTotalW / 2 : 0;
        const adjShiftX = shiftActive ? -comboTotalW / 2 : 0;

        // Ghost baseline outline (0,0 default, spanning Judge + Combo)
        const ghostTotalW = hasComboGeom
          ? Math.max(baseW, numKf.x + baseComboTotalW)
          : baseW;
        const gx = toScreenX(baseX + baseShiftX);
        const gw = ghostTotalW * scale;
        const gh = baseH * scale;
        const gy = toScreenY(baseY + judgeLiftShift + baseH);

        const hasDelta =
          jOff.x !== 0 || jOff.y !== 0 || jOff.w !== 0 || jOff.h !== 0 || jOff.a < 0;

        if (hasDelta) {
          ctx.save();
          ctx.strokeStyle = "rgba(148, 163, 184, 0.5)";
          ctx.setLineDash([4, 4]);
          ctx.lineWidth = 1;
          ctx.strokeRect(gx, gy, gw, gh);
          ctx.restore();
        }

        const adjX = baseX + jOff.x - jOff.w / 2 + adjShiftX;
        const adjY = baseY + judgeLiftShift + jOff.y - jOff.h / 2;

        const ax = toScreenX(adjX);
        const aw = adjW * scale;
        const ah = adjH * scale;
        const ay = toScreenY(adjY + adjH);
        const alpha = Math.max(0.08, Math.min(1, (255 + jOff.a) / 255));

        if (jSprite && jImg) {
          const total = Math.max(1, jSprite.divx * jSprite.divy);
          const cyc = jSprite.cycle > 0 ? jSprite.cycle : 120;
          const frame = Math.floor(((elapsed % cyc) / cyc) * total);
          drawSpriteFrame(ctx, jImg, jSprite, frame, ax, ay, aw, ah, jDest?.blend ?? 0, alpha);
        } else {
          // Clean stylized fallback PGREAT text if judge image isn't resolved
          ctx.save();
          ctx.globalAlpha = alpha;
          ctx.font = `800 ${Math.max(14, Math.round(ah * 0.68))}px "Segoe UI", sans-serif`;
          ctx.textAlign = "center";
          ctx.textBaseline = "middle";
          const colors = ["#38bdf8", "#facc15", "#fb923c", "#c084fc", "#f43f5e", "#94a3b8"];
          ctx.fillStyle = colors[gradeIdx % colors.length];
          ctx.fillText(
            `${JUDGE_LABELS[gradeIdx] || "PGREAT"}${showCombo ? " 573" : ""}`,
            ax + aw / 2,
            ay + ah / 2
          );
          ctx.restore();
        }

        // Draw live animated Combo digits right beside Judge (relative to judge origin, synced animation!)
        if (hasComboGeom && nSprite && nImg) {
          const numRelX = numKf.x * widthRatio;
          const numRelY = numKf.y * heightRatio;
          const divx = Math.max(1, nSprite.divx);
          const divy = Math.max(1, nSprite.divy);
          const nCyc = nSprite.cycle > 0 ? nSprite.cycle : (jSprite?.cycle || 120);
          const horizontalDigits = divx >= 10 || divy < 10;
          const animFrames = horizontalDigits ? divy : divx;
          const animIdx =
            animFrames > 1 && nCyc > 0
              ? Math.floor(((elapsed % nCyc) / nCyc) * animFrames)
              : 0;

          // Handle SkinNumber align (0=right, 1=left, 2=center) when combo has fewer digits than keta
          const keta = nSprite.digit && nSprite.digit > 0 ? nSprite.digit : comboDigits.length;
          const padSlots =
            nSprite.align === 2
              ? Math.max(0, (keta - comboDigits.length) / 2)
              : nSprite.align === 0 && !judgeGroup?.shift
              ? Math.max(0, keta - comboDigits.length)
              : 0;
          const alignShift = judgeGroup?.shift ? 0 : padSlots * (adjDigitW + digitSpace);

          const startSkinX = adjX + numRelX + alignShift;
          const digitSkinY = adjY + numRelY;
          const dw = adjDigitW * scale;
          const dh = adjDigitH * scale;
          const dy = toScreenY(digitSkinY + adjDigitH);

          comboDigits.forEach((digit, k) => {
            const dx = toScreenX(startSkinX + k * (adjDigitW + digitSpace));
            const frameIdx = horizontalDigits
              ? animIdx * divx + digit
              : digit * divx + animIdx;
            drawSpriteFrame(ctx, nImg, nSprite, frameIdx, dx, dy, dw, dh, nDest?.blend ?? 0, alpha);
          });
        }

        // Crisp height measurement ruler from judgement line to judge center (always unclipped!)
        const rulerX = originX + drawW + 10;
        const judgeCenterY = Math.max(screenTopY + 6, Math.min(screenBotY - 6, ay + ah / 2));
        const heightRelJudgeLine = Math.round(adjY - effJudgeY);
        const signStr = heightRelJudgeLine >= 0 ? "+" : "";
        ctx.save();
        ctx.strokeStyle = "#38bdf8";
        ctx.lineWidth = 1.25;
        ctx.beginPath();
        ctx.moveTo(rulerX, judgeScreenY);
        ctx.lineTo(rulerX, judgeCenterY);
        ctx.moveTo(rulerX - 4, judgeScreenY);
        ctx.lineTo(rulerX + 4, judgeScreenY);
        ctx.moveTo(rulerX - 4, judgeCenterY);
        ctx.lineTo(rulerX + 4, judgeCenterY);
        ctx.stroke();

        ctx.fillStyle = "#7dd3fc";
        ctx.font = '600 11px "Cascadia Code", Consolas, monospace';
        ctx.textAlign = "left";
        ctx.textBaseline = "middle";
        const rawMidY = (judgeScreenY + judgeCenterY) / 2;
        const labelY = Math.max(20, Math.min(H - 26, rawMidY));
        ctx.fillText(`${signStr}${heightRelJudgeLine}px`, rulerX + 7, labelY);
        if (jOff.y !== 0) {
          ctx.fillStyle = "#fde047";
          ctx.fillText(
            `ΔY ${jOff.y > 0 ? "+" : ""}${jOff.y}`,
            rulerX + 7,
            Math.min(H - 12, labelY + 14)
          );
        }
        ctx.restore();
      }
    };

    const render = (now: number) => {
      const dpr = window.devicePixelRatio || 1;
      const cssW = canvas.clientWidth || 420;
      const cssH = canvas.clientHeight || 380;
      if (canvas.width !== Math.round(cssW * dpr) || canvas.height !== Math.round(cssH * dpr)) {
        canvas.width = Math.round(cssW * dpr);
        canvas.height = Math.round(cssH * dpr);
      }
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      ctx.textAlign = "left";
      ctx.textBaseline = "alphabetic";

      const elapsed = playing ? (now - startTs) * speed : 0;

      // === RAW SPRITESHEET MODE ===
      if (rawSheetMode && target.kind === "file") {
        drawCheckerOrDarkBg(cssW, cssH, false);
        const img =
          (activeVariant ? loadedImgs[activeVariant.sprite.srcId] : null) ||
          loadedImgs["__direct__"];
        if (img) {
          const pad = 18;
          const sc = Math.min(
            (cssW - pad * 2) / img.naturalWidth,
            (cssH - pad * 2) / img.naturalHeight
          );
          const dw = img.naturalWidth * sc;
          const dh = img.naturalHeight * sc;
          const dx = (cssW - dw) / 2;
          const dy = (cssH - dh) / 2;
          ctx.drawImage(img, dx, dy, dw, dh);

          if (showGrid && activeVariant) {
            const sp = activeVariant.sprite;
            const sw = (sp.w <= 0 ? img.naturalWidth : sp.w) * sc;
            const sh = (sp.h <= 0 ? img.naturalHeight : sp.h) * sc;
            const sx = dx + Math.max(0, sp.x) * sc;
            const sy = dy + Math.max(0, sp.y) * sc;
            const dxCount = Math.max(1, sp.divx);
            const dyCount = Math.max(1, sp.divy);
            ctx.strokeStyle = "rgba(56, 189, 248, 0.75)";
            ctx.lineWidth = 1;
            ctx.strokeRect(sx, sy, sw, sh);
            for (let c = 1; c < dxCount; c++) {
              ctx.beginPath();
              ctx.moveTo(sx + (sw * c) / dxCount, sy);
              ctx.lineTo(sx + (sw * c) / dxCount, sy + sh);
              ctx.stroke();
            }
            for (let r = 1; r < dyCount; r++) {
              ctx.beginPath();
              ctx.moveTo(sx, sy + (sh * r) / dyCount);
              ctx.lineTo(sx + sw, sy + (sh * r) / dyCount);
              ctx.stroke();
            }
          }

          ctx.fillStyle = "rgba(15,23,42,0.75)";
          ctx.fillRect(8, cssH - 26, 150, 20);
          ctx.fillStyle = "#e2e8f0";
          ctx.font = '11px "Cascadia Code", monospace';
          ctx.fillText(`${img.naturalWidth} × ${img.naturalHeight} px`, 14, cssH - 12);
        }
        return;
      }

      // === SIMULATED IN-GAME PREVIEW MODES ===
      const pk = previewAnalysis.partKind;

      if (pk === "overview") {
        drawPlayfieldStage(cssW, cssH, elapsed, {
          scrollNotes: true,
          showJudge: true,
          judgeGradeIdx: judgeGrade,
        });
      } else if (pk === "notes") {
        drawPlayfieldStage(cssW, cssH, elapsed, {
          scrollNotes: playing,
          showJudge: false,
        });
      } else if (pk === "judge") {
        drawPlayfieldStage(cssW, cssH, elapsed, {
          scrollNotes: false,
          showJudge: true,
          judgeGradeIdx: judgeGrade,
        });
      } else if (pk === "offset_judge" && target.kind === "offset") {
        drawPlayfieldStage(cssW, cssH, elapsed, {
          scrollNotes: false,
          showJudge: true,
          judgeGradeIdx: judgeGrade,
          highlightJudgeOffset: target.offsetVal,
        });
      } else if (pk === "offset_notes" && target.kind === "offset") {
        drawPlayfieldStage(cssW, cssH, elapsed, {
          scrollNotes: playing,
          showJudge: false,
          notesOffsetH: target.offsetVal.h,
        });
      } else if (pk === "lanecover" || pk === "lift") {
        const img =
          (activeVariant ? loadedImgs[activeVariant.sprite.srcId] : null) ||
          loadedImgs["__direct__"];
        drawPlayfieldStage(cssW, cssH, elapsed, {
          scrollNotes: false,
          showJudge: false,
          coverImg: img,
          coverKind: pk,
          coverPct: coverPercent,
        });
      } else if (pk === "keybeam") {
        const img =
          (activeVariant ? loadedImgs[activeVariant.sprite.srcId] : null) ||
          loadedImgs["__direct__"];
        const sp: SkinSpriteDef = activeVariant?.sprite || {
          id: "keybeam",
          srcId: "__direct__",
          kind: "image",
          x: 0,
          y: 0,
          w: -1,
          h: -1,
          divx: 1,
          divy: 1,
          cycle: 0,
          timerId: 0,
        };
        drawPlayfieldStage(cssW, cssH, elapsed, {
          scrollNotes: false,
          showJudge: false,
          keybeamImg: img,
          keybeamSprite: sp,
        });
      } else if (pk === "bomb" || pk === "fullcombo" || pk === "offset_bomb") {
        // Real Bomb / Fullcombo Animation Stage!
        drawCheckerOrDarkBg(cssW, cssH, true);

        let sp: SkinSpriteDef | undefined = activeVariant?.sprite;
        let dest = activeVariant?.dest;
        if (pk === "offset_bomb") {
          sp = detail.sprites.find(
            (s) => s.timerId >= 50 && s.timerId <= 59 && s.divx * s.divy > 1
          );
          if (sp) dest = destById.get(sp.id)?.[0];
        }

        const img = (sp ? loadedImgs[sp.srcId] : null) || loadedImgs["__direct__"];

        // Subtle lane + judgement line reference centered behind bomb
        const cx = cssW / 2;
        const cy = cssH * 0.56;
        ctx.fillStyle = "rgba(56, 189, 248, 0.06)";
        ctx.fillRect(cx - 28, 16, 56, cy - 16);
        ctx.strokeStyle = "rgba(255,255,255,0.12)";
        ctx.lineWidth = 1;
        ctx.strokeRect(cx - 28, 16, 56, cy - 16);
        ctx.fillStyle = "rgba(239, 68, 68, 0.75)";
        ctx.fillRect(cx - 90, cy - 2, 180, 4);

        if (img) {
          // If no AST sprite matched (e.g. LR2 skin or inactive bomb standard option), infer strip grid cleanly!
          const fileHint =
            target.kind === "file"
              ? `${target.fileDef.name} ${target.fileDef.pattern}`.toLowerCase()
              : "";
          const isOadxSheet =
            /oadx/.test(fileHint) ||
            (img.naturalWidth % 16 === 0 &&
              img.naturalHeight % 4 === 0 &&
              Math.abs(img.naturalWidth / 16 / (img.naturalHeight / 4) - 1) < 0.35);
          const isMcBombSheet =
            img.naturalWidth === 6400 && img.naturalHeight >= 900;

          const effectiveSp: SkinSpriteDef =
            sp ||
            (isMcBombSheet
              ? {
                  id: "inferred-mc-bomb",
                  srcId: "__direct__",
                  kind: "image",
                  x: 0,
                  y: 0,
                  w: img.naturalWidth,
                  h: 300,
                  divx: 16,
                  divy: 1,
                  cycle: 251,
                  timerId: 51,
                }
              : isOadxSheet
              ? {
                  id: "inferred-oadx-bomb",
                  srcId: "__direct__",
                  kind: "image",
                  x: 0,
                  y: 0,
                  w: img.naturalWidth,
                  h: Math.floor(img.naturalHeight / 4),
                  divx: 16,
                  divy: 1,
                  cycle: 251,
                  timerId: 51,
                }
              : {
                  id: "inferred",
                  srcId: "__direct__",
                  kind: "image",
                  x: 0,
                  y: 0,
                  w: img.naturalWidth,
                  h: img.naturalHeight,
                  divx:
                    img.naturalWidth / Math.max(1, img.naturalHeight) >= 3
                      ? Math.max(1, Math.round(img.naturalWidth / img.naturalHeight))
                      : 1,
                  divy: 1,
                  cycle: 251,
                  timerId: 51,
                });

          const divx = Math.max(1, effectiveSp.divx);
          const divy = Math.max(1, effectiveSp.divy);
          const totalFrames = divx * divy;
          const cycleMs = effectiveSp.cycle > 0 ? effectiveSp.cycle : 251;

          // Realistic beat repeat: bomb animation plays across cycleMs, with brief 120ms breath between hits
          const beatPeriod = cycleMs + 140;
          const frame = playing
            ? (() => {
                const phase = elapsed % beatPeriod;
                if (phase >= cycleMs) return totalFrames - 1;
                return Math.min(totalFrames - 1, Math.floor((phase / cycleMs) * totalFrames));
              })()
            : manualFrame % totalFrames;

          const visible = !playing || elapsed % beatPeriod < cycleMs;

          const srcW = effectiveSp.w <= 0 ? img.naturalWidth : effectiveSp.w;
          const srcH = effectiveSp.h <= 0 ? img.naturalHeight : effectiveSp.h;
          const frameW = srcW / divx;
          const frameH = srcH / divy;

          // Scale nicely to stage + respect Bomb Size offset if editing bomb size!
          let sizeMul = 1;
          if (pk === "offset_bomb" && target.kind === "offset") {
            const wVal = target.offsetVal.w;
            if (wVal > 0 && wVal <= 200) {
              sizeMul = wVal / 100;
            } else if (wVal < 0) {
              sizeMul = Math.max(0.25, 1 + wVal / 100);
            }
          }
          const fitScale = Math.min((cssW * 0.72) / frameW, (cssH * 0.72) / frameH, 1.35) * sizeMul;
          const dw = frameW * fitScale;
          const dh = frameH * fitScale;

          if (visible) {
            // Bombs in BMS almost universally render additive (blend=2)
            const blend = dest?.blend === 1 ? 1 : 2;
            drawSpriteFrame(
              ctx,
              img,
              effectiveSp,
              frame,
              cx - dw / 2,
              cy - dh / 2,
              dw,
              dh,
              blend,
              1
            );
          }

          if (now - lastHudUpdate > 60) {
            lastHudUpdate = now;
            setLiveFrameHud({ frame: frame + 1, total: totalFrames, cycle: cycleMs });
          }
        }
      } else if (pk === "offset_generic" && target.kind === "offset") {
        // Generic CustomOffset preview (brightness/dimming, judgeline height, or 16:9 screen minimap)
        const od = target.offsetDef;
        const ov = target.offsetVal;
        const hint = od.name.toLowerCase();

        if (/判定ライン|judgeline/.test(hint)) {
          const isAbsoluteHeight = /デフォルト値12|0以下/.test(hint);
          drawPlayfieldStage(cssW, cssH, elapsed, {
            scrollNotes: false,
            showJudge: false,
            judgeLineOffsetH: isAbsoluteHeight
              ? ov.h <= 0
                ? 0
                : ov.h - 12
              : ov.h,
          });
        } else if (/レーン|lane/.test(hint) && od.a) {
          drawPlayfieldStage(cssW, cssH, elapsed, {
            scrollNotes: true,
            showJudge: false,
            laneAlphaDim: Math.max(0, ov.a),
          });
        } else {
          // Scaled 16:9 full screen blueprint showing playfield + exact affected destinations moving live!
          drawCheckerOrDarkBg(cssW, cssH, true);
          const pad = 20;
          const sc = Math.min(
            (cssW - pad * 2) / detail.canvasW,
            (cssH - pad * 2) / detail.canvasH
          );
          const sw = detail.canvasW * sc;
          const sh = detail.canvasH * sc;
          const ox = (cssW - sw) / 2;
          const oy = (cssH - sh) / 2;

          ctx.fillStyle = "#090c12";
          ctx.fillRect(ox, oy, sw, sh);
          ctx.strokeStyle = "rgba(255,255,255,0.2)";
          ctx.lineWidth = 1;
          ctx.strokeRect(ox, oy, sw, sh);

          // Draw playfield reference rectangle
          const pf = playfieldBounds;
          const pfx = ox + pf.minX * sc;
          const pfw = pf.width * sc;
          const pfh = pf.height * sc;
          const pfy = oy + (detail.canvasH - pf.judgeY - pf.height) * sc;
          ctx.fillStyle = "rgba(56, 189, 248, 0.1)";
          ctx.fillRect(pfx, pfy, pfw, pfh);
          ctx.strokeStyle = "rgba(56, 189, 248, 0.45)";
          ctx.strokeRect(pfx, pfy, pfw, pfh);

          // Draw affected destinations (ghost + live offset)
          const affected =
            ("affectedDests" in previewAnalysis ? previewAnalysis.affectedDests : []) || [];
          for (const d of affected.slice(0, 24)) {
            const kf = resolveKeyframe(d, 0);
            if (kf.w <= 0 || kf.h <= 0) continue;
            const gx = ox + kf.x * sc;
            const gw = kf.w * sc;
            const gh = kf.h * sc;
            const gy = oy + (detail.canvasH - kf.y - kf.h) * sc;

            ctx.save();
            ctx.strokeStyle = "rgba(148,163,184,0.45)";
            ctx.setLineDash([3, 3]);
            ctx.strokeRect(gx, gy, gw, gh);
            ctx.restore();

            const ax = ox + (kf.x + ov.x) * sc;
            const aw = Math.max(4, (kf.w + ov.w) * sc);
            const ah = Math.max(4, (kf.h + ov.h) * sc);
            const ay = oy + (detail.canvasH - (kf.y + ov.y) - (kf.h + ov.h)) * sc;
            const alpha = od.a ? Math.max(0.08, Math.min(1, (255 - Math.abs(ov.a)) / 255)) : 0.85;

            ctx.fillStyle = `rgba(56, 189, 248, ${0.35 * alpha})`;
            ctx.fillRect(ax, ay, aw, ah);
            ctx.strokeStyle = "#38bdf8";
            ctx.lineWidth = 1.5;
            ctx.strokeRect(ax, ay, aw, ah);
          }

          ctx.fillStyle = "#94a3b8";
          ctx.font = '11px "Cascadia Code", monospace';
          ctx.fillText(
            `${detail.canvasW}×${detail.canvasH} · ${affected.length} ${t.skins.offsetBoundElements} #${od.id}`,
            ox + 8,
            oy + sh - 8
          );
        }
      } else {
        // General sprite / static graphic preview
        drawCheckerOrDarkBg(cssW, cssH, true);
        const img =
          (activeVariant ? loadedImgs[activeVariant.sprite.srcId] : null) ||
          loadedImgs["__direct__"];
        if (img) {
          const sp = activeVariant?.sprite;
          const total = sp ? Math.max(1, sp.divx * sp.divy) : 1;
          const cycle = sp && sp.cycle > 0 ? sp.cycle : 400;
          const frame =
            total > 1
              ? playing
                ? Math.floor(((elapsed % cycle) / cycle) * total)
                : manualFrame % total
              : 0;
          const srcW = sp && sp.w > 0 ? sp.w / Math.max(1, sp.divx) : img.naturalWidth;
          const srcH = sp && sp.h > 0 ? sp.h / Math.max(1, sp.divy) : img.naturalHeight;
          const sc = Math.min((cssW - 36) / srcW, (cssH - 36) / srcH, 1.5);
          const dw = srcW * sc;
          const dh = srcH * sc;

          if (sp) {
            drawSpriteFrame(
              ctx,
              img,
              sp,
              frame,
              (cssW - dw) / 2,
              (cssH - dh) / 2,
              dw,
              dh,
              activeVariant?.dest?.blend ?? 0,
              1
            );
          } else {
            ctx.drawImage(img, (cssW - dw) / 2, (cssH - dh) / 2, dw, dh);
          }
          if (now - lastHudUpdate > 80) {
            lastHudUpdate = now;
            setLiveFrameHud({ frame: frame + 1, total, cycle });
          }
        } else if (assetError) {
          ctx.fillStyle = "#94a3b8";
          ctx.font = '12px "Segoe UI", sans-serif';
          ctx.textAlign = "center";
          ctx.fillText(t.skins.previewNoImage, cssW / 2, cssH / 2);
        }
      }

      if (playing) {
        rafId = requestAnimationFrame(render);
      }
    };

    rafId = requestAnimationFrame(render);
    let ro: ResizeObserver | null = null;
    if (typeof ResizeObserver !== "undefined" && canvas.parentElement) {
      ro = new ResizeObserver(() => {
        if (!playing || rawSheetMode) {
          cancelAnimationFrame(rafId);
          rafId = requestAnimationFrame(render);
        }
      });
      ro.observe(canvas.parentElement);
    }
    return () => {
      ro?.disconnect();
      cancelAnimationFrame(rafId);
    };
  }, [
    playing,
    speed,
    rawSheetMode,
    showGrid,
    judgeGrade,
    coverPercent,
    applyLift,
    playerLiftPct,
    showLn,
    manualFrame,
    activeVariant,
    loadedImgs,
    assetError,
    previewAnalysis,
    playfieldBounds,
    target,
    detail,
    offsetValues,
    spriteById,
    destById,
    t.skins.previewNoImage,
    t.skins.offsetBoundElements,
  ]);

  const titleText =
    target.kind === "file"
      ? target.fileDef.name
      : target.kind === "offset"
      ? target.offsetDef.name
      : detail.header.name;

  const isAnimatedEffect =
    previewAnalysis.partKind === "bomb" ||
    previewAnalysis.partKind === "fullcombo" ||
    previewAnalysis.partKind === "offset_bomb";
  const isJudgeMode =
    previewAnalysis.partKind === "judge" ||
    previewAnalysis.partKind === "offset_judge" ||
    previewAnalysis.partKind === "overview";
  const isCoverMode =
    previewAnalysis.partKind === "lanecover" || previewAnalysis.partKind === "lift";

  return (
    <div className="surface-card flex flex-1 flex-col overflow-hidden h-full">
      {/* Preview Header */}
      <div className="px-4 py-3 border-b border-[var(--border-subtle)] flex items-center justify-between gap-2">
        <div className="min-w-0">
          <div className="flex items-center gap-2">
            <Sparkles className="w-3.5 h-3.5 text-[var(--accent)] shrink-0" />
            <span className="text-[13px] font-semibold text-[var(--text-primary)] truncate">
              {titleText}
            </span>
          </div>
          <div className="text-[11px] text-[var(--text-tertiary)] font-mono truncate mt-0.5">
            {target.kind === "file"
              ? target.selectedFile || target.fileDef.defaultName || t.skins.defaultChoice
              : target.kind === "offset"
              ? `Offset #${target.offsetDef.id} · X:${target.offsetVal.x} Y:${target.offsetVal.y} W:${target.offsetVal.w} H:${target.offsetVal.h} A:${target.offsetVal.a}`
              : `${detail.canvasW}×${detail.canvasH}`}
          </div>
        </div>

        <div className="flex items-center gap-1.5 shrink-0">
          {target.kind === "file" && (
            <button
              onClick={() => setRawSheetMode((v) => !v)}
              className={`h-7 px-2.5 rounded-[6px] text-[11px] font-medium border flex items-center gap-1 transition ${
                rawSheetMode
                  ? "bg-[var(--accent-soft)] border-[var(--accent-border)] text-[var(--accent-text)]"
                  : "bg-[var(--bg-surface)] border-[var(--border-default)] text-[var(--text-secondary)] hover:bg-[var(--bg-surface-hover)]"
              }`}
            >
              {rawSheetMode ? <Eye className="w-3 h-3" /> : <Layers className="w-3 h-3" />}
              {rawSheetMode ? t.skins.modeSimulated : t.skins.modeRawSheet}
            </button>
          )}
        </div>
      </div>

      {/* Sub-variant switcher (e.g., Normal Bomb vs LN Bomb) */}
      {target.kind === "file" && previewAnalysis.variants.length > 1 && (
        <div className="px-3 py-2 border-b border-[var(--border-subtle)] bg-[var(--bg-surface-subtle)] flex items-center gap-1.5 overflow-x-auto">
          {previewAnalysis.variants.slice(0, 8).map((v, i) => (
            <button
              key={v.sprite.id + i}
              onClick={() => setSelectedVariantIdx(i)}
              className={`px-2 py-0.5 rounded-[5px] text-[11px] font-mono shrink-0 border transition ${
                selectedVariantIdx === i
                  ? "bg-[var(--bg-surface)] border-[var(--accent)] text-[var(--accent-text)] font-semibold"
                  : "bg-transparent border-transparent text-[var(--text-secondary)] hover:bg-black/5"
              }`}
            >
              {v.label}
              {v.sprite.cycle > 0 && ` (${v.sprite.cycle}ms)`}
            </button>
          ))}
        </div>
      )}

      {/* Live 60fps Canvas Viewport */}
      <div className="relative min-h-[240px] flex-1 overflow-hidden bg-[#0e1118]">
        <canvas ref={canvasRef} className="absolute inset-0 w-full h-full block" />

        {/* Live Spec Pill Overlay */}
        <div className="absolute top-2.5 left-2.5 flex flex-wrap gap-1.5 pointer-events-none">
          {isAnimatedEffect && !rawSheetMode && (
            <span className="px-2 py-0.5 rounded bg-black/65 text-sky-300 text-[11px] font-mono backdrop-blur-xs">
              {t.skins.hudFrame} {liveFrameHud.frame}/{liveFrameHud.total} · {liveFrameHud.cycle}ms · {t.skins.hudAdditive}
            </span>
          )}
          {previewAnalysis.partKind === "notes" && (
            <span className="px-2 py-0.5 rounded bg-black/65 text-sky-300 text-[11px] font-mono">
              {playfieldBounds.lanes.length} {t.skins.hudLanes}
            </span>
          )}
        </div>

        {assetError && !loadedImgs["__direct__"] && (
          <div className="absolute bottom-3 left-3 right-3 px-3 py-2 rounded-lg bg-black/75 border border-amber-400/40 text-amber-200 text-[11px] flex items-center gap-2">
            <AlertCircle className="w-3.5 h-3.5 shrink-0" />
            <span className="truncate">{t.skins.previewUnsupportedAsset}</span>
          </div>
        )}
      </div>

      {/* Interactive Preview Controls Footer */}
      <div className="px-3.5 py-2.5 border-t border-[var(--border-subtle)] bg-[var(--bg-surface-subtle)] flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-center gap-1.5">
          {!rawSheetMode && (
            <>
              <button
                onClick={() => setPlaying((p) => !p)}
                className="fluent-btn-secondary h-7 px-2.5 rounded-[6px] text-[11px] font-medium flex items-center gap-1"
              >
                {playing ? <Pause className="w-3 h-3" /> : <Play className="w-3 h-3" />}
                {playing ? t.skins.pause : t.skins.play}
              </button>

              <div className="inline-flex items-center rounded-[6px] border border-[var(--border-default)] bg-[var(--bg-surface)] overflow-hidden text-[11px] font-mono">
                {[0.25, 0.5, 1, 2].map((s) => (
                  <button
                    key={s}
                    onClick={() => setSpeed(s)}
                    className={`px-2 py-1 transition ${
                      speed === s
                        ? "bg-[var(--accent)] text-white font-semibold"
                        : "text-[var(--text-secondary)] hover:bg-[var(--bg-surface-hover)]"
                    }`}
                  >
                    {s}×
                  </button>
                ))}
              </div>
            </>
          )}

          {rawSheetMode && (
            <button
              onClick={() => setShowGrid((g) => !g)}
              className="fluent-btn-secondary h-7 px-2.5 rounded-[6px] text-[11px] font-medium flex items-center gap-1"
            >
              <Grid className="w-3 h-3" />
              {t.skins.frameGrid}
            </button>
          )}
        </div>

        {/* Context-specific controls */}
        <div className="flex items-center gap-2">
          {!playing && isAnimatedEffect && liveFrameHud.total > 1 && (
            <input
              type="range"
              min={0}
              max={Math.max(0, liveFrameHud.total - 1)}
              value={manualFrame}
              onChange={(e) => setManualFrame(Number(e.target.value))}
              className="w-24 accent-[var(--accent)]"
            />
          )}

          {isJudgeMode && !rawSheetMode && (
            <>
              {playerLiftPct > 0 && (
                <button
                  onClick={() => setApplyLift((v) => !v)}
                  className={`h-7 px-2 rounded-[6px] text-[10px] font-mono font-semibold border transition ${
                    applyLift
                      ? "bg-[var(--accent-soft)] border-[var(--accent-border)] text-[var(--accent-text)]"
                      : "bg-[var(--bg-surface)] border-[var(--border-default)] text-[var(--text-tertiary)]"
                  }`}
                >
                  LIFT {Math.round(playerLiftPct)}%
                </button>
              )}
              <div className="inline-flex items-center gap-0.5 rounded-[6px] border border-[var(--border-default)] bg-[var(--bg-surface)] p-0.5 text-[10px] font-semibold">
                {JUDGE_LABELS.slice(0, 5).map((lbl, idx) => (
                  <button
                    key={lbl}
                    onClick={() => setJudgeGrade(idx)}
                    className={`px-1.5 py-0.5 rounded-[4px] transition ${
                      judgeGrade === idx
                        ? "bg-[var(--accent)] text-white"
                        : "text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                    }`}
                  >
                    {lbl.slice(0, 2)}
                  </button>
                ))}
              </div>
            </>
          )}

          {isCoverMode && !rawSheetMode && (
            <div className="flex items-center gap-1.5 text-[11px] text-[var(--text-secondary)]">
              <Gauge className="w-3.5 h-3.5" />
              <input
                type="range"
                min={5}
                max={85}
                value={coverPercent}
                onChange={(e) => setCoverPercent(Number(e.target.value))}
                className="w-24 accent-[var(--accent)]"
              />
              <span className="font-mono tabular-nums w-8">{coverPercent}%</span>
            </div>
          )}

          {previewAnalysis.partKind === "notes" && !rawSheetMode && (
            <label className="inline-flex items-center gap-1.5 text-[11px] text-[var(--text-secondary)]">
              <input
                type="checkbox"
                checked={showLn}
                onChange={(e) => setShowLn(e.target.checked)}
                className="rounded accent-[var(--accent)]"
              />
              LN
            </label>
          )}
        </div>
      </div>
    </div>
  );
};
