import { useEffect, useRef, useState } from "react";
import { api } from "../api";
import {
  coreKey,
  DEFAULT_FALLBACK_CORE_CAPABILITIES,
  resolveCoreCapabilitiesFromScan,
  type CoreJarCapabilities,
  type CoreJarInfo,
  type GameScanResult,
} from "../types";

const scanScopedCapabilityCache = new WeakMap<
  readonly CoreJarInfo[],
  Map<string, CoreJarCapabilities>
>();

function setScopedCachedCapabilities(
  scopeObj: readonly CoreJarInfo[],
  key: string,
  caps: CoreJarCapabilities
): void {
  let scopeMap = scanScopedCapabilityCache.get(scopeObj);
  if (!scopeMap) {
    scopeMap = new Map<string, CoreJarCapabilities>();
    scanScopedCapabilityCache.set(scopeObj, scopeMap);
  }
  scopeMap.set(key, caps);
}

/**
 * Resolve core JAR capabilities from the current scan result when available,
 * falling back to an inspected IPC lookup scoped per scan coreJars array.
 */
export function useCoreCapabilities(
  gameDir: string,
  selectedCoreJar: string | null | undefined,
  scan: GameScanResult | null
): { capabilities: CoreJarCapabilities; resolved: boolean } {
  const scopeObj: readonly CoreJarInfo[] | null = scan?.coreJars ?? null;
  const scanMatch = resolveCoreCapabilitiesFromScan(gameDir, selectedCoreJar, scan);
  const trimmedDir = gameDir.trim();
  const trimmedJar = (selectedCoreJar ?? "").trim();
  const cacheKey =
    trimmedDir && trimmedJar
      ? `${coreKey(trimmedDir).replace(/\/+$/, "")}|${coreKey(trimmedJar)}`
      : "";

  const scopedCachedMatch =
    !scanMatch && cacheKey && scopeObj !== null
      ? (scanScopedCapabilityCache.get(scopeObj)?.get(cacheKey) ?? null)
      : null;

  const requestSeqRef = useRef(0);
  const [asyncResult, setAsyncResult] = useState<{
    key: string;
    scopeObj: readonly CoreJarInfo[] | null;
    capabilities: CoreJarCapabilities;
  } | null>(null);

  const needsIpc = !scanMatch && !scopedCachedMatch && Boolean(cacheKey);

  useEffect(() => {
    if (!needsIpc) return;
    let cancelled = false;
    const reqSeq = ++requestSeqRef.current;
    const targetKey = cacheKey;
    const targetScope = scopeObj;

    api
      .inspectCoreCapabilities(trimmedDir, trimmedJar)
      .then((caps) => {
        if (cancelled || reqSeq !== requestSeqRef.current) return;
        if (targetScope !== null) {
          setScopedCachedCapabilities(targetScope, targetKey, caps);
        }
        setAsyncResult({ key: targetKey, scopeObj: targetScope, capabilities: caps });
      })
      .catch(() => {
        if (!cancelled && reqSeq === requestSeqRef.current) {
          setAsyncResult(null);
        }
      });
    return () => {
      cancelled = true;
    };
  }, [needsIpc, cacheKey, trimmedDir, trimmedJar, scopeObj]);

  if (scanMatch) {
    return { capabilities: scanMatch, resolved: true };
  }
  if (scopedCachedMatch) {
    return { capabilities: scopedCachedMatch, resolved: true };
  }
  if (
    cacheKey &&
    asyncResult?.key === cacheKey &&
    asyncResult.scopeObj === scopeObj
  ) {
    return { capabilities: asyncResult.capabilities, resolved: true };
  }
  return { capabilities: DEFAULT_FALLBACK_CORE_CAPABILITIES, resolved: false };
}
