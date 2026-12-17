import { useEffect, useState } from "react";
import { api } from "../api";
import {
  coreKey,
  DEFAULT_FALLBACK_CORE_CAPABILITIES,
  resolveCoreCapabilitiesFromScan,
  type CoreJarCapabilities,
  type GameScanResult,
} from "../types";

const MAX_CAPABILITY_CACHE_SIZE = 64;
const capabilityCache = new Map<string, CoreJarCapabilities>();

function setCachedCapabilities(key: string, caps: CoreJarCapabilities): void {
  if (capabilityCache.has(key)) {
    capabilityCache.delete(key);
  } else if (capabilityCache.size >= MAX_CAPABILITY_CACHE_SIZE) {
    const oldestKey = capabilityCache.keys().next().value;
    if (oldestKey !== undefined) {
      capabilityCache.delete(oldestKey);
    }
  }
  capabilityCache.set(key, caps);
}

/**
 * Resolve core JAR capabilities from the current scan result when available,
 * falling back to an inspected IPC lookup cached per (gameDir, selectedCoreJar).
 */
export function useCoreCapabilities(
  gameDir: string,
  selectedCoreJar: string | null | undefined,
  scan: GameScanResult | null
): { capabilities: CoreJarCapabilities; resolved: boolean } {
  const scanMatch = resolveCoreCapabilitiesFromScan(gameDir, selectedCoreJar, scan);
  const trimmedDir = gameDir.trim();
  const trimmedJar = (selectedCoreJar ?? "").trim();
  const cacheKey =
    trimmedDir && trimmedJar
      ? `${coreKey(trimmedDir).replace(/\/+$/, "")}|${coreKey(trimmedJar)}`
      : "";

  const cachedMatch =
    !scanMatch && cacheKey ? (capabilityCache.get(cacheKey) ?? null) : null;

  const [asyncResult, setAsyncResult] = useState<{
    key: string;
    capabilities: CoreJarCapabilities;
  } | null>(null);

  const needsIpc = !scanMatch && !cachedMatch && Boolean(cacheKey);

  useEffect(() => {
    if (!needsIpc) return;
    let cancelled = false;
    api
      .inspectCoreCapabilities(trimmedDir, trimmedJar)
      .then((caps) => {
        if (cancelled) return;
        setCachedCapabilities(cacheKey, caps);
        setAsyncResult({ key: cacheKey, capabilities: caps });
      })
      .catch(() => {
        // Leave unresolved with safe fallback capabilities on error.
      });
    return () => {
      cancelled = true;
    };
  }, [needsIpc, cacheKey, trimmedDir, trimmedJar]);

  if (scanMatch) {
    return { capabilities: scanMatch, resolved: true };
  }
  if (cachedMatch) {
    return { capabilities: cachedMatch, resolved: true };
  }
  if (cacheKey && asyncResult?.key === cacheKey) {
    return { capabilities: asyncResult.capabilities, resolved: true };
  }
  return { capabilities: DEFAULT_FALLBACK_CORE_CAPABILITIES, resolved: false };
}
