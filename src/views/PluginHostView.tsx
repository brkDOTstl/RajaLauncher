import React, { useCallback, useEffect, useMemo, useRef } from "react";
import { convertFileSrc } from "@tauri-apps/api/core";
import { openUrl } from "@tauri-apps/plugin-opener";
import { api, isTauriEnv } from "../api";
import type {
  GameInstance,
  Language,
  LauncherData,
  PluginBridgeContext,
  PluginHttpRequest,
  PluginUiDescriptor,
} from "../types";

interface Props {
  instance: GameInstance;
  plugin: PluginUiDescriptor;
  theme: "light" | "dark";
  language: Language;
  gameRunning: boolean;
  onDataUpdated: (next: LauncherData) => void;
  notify: (msg: string, isError?: boolean) => void;
}

const FLUENT_CSS_VAR_NAMES = [
  "--bg-sidebar",
  "--bg-canvas",
  "--bg-surface",
  "--bg-surface-subtle",
  "--bg-surface-hover",
  "--bg-control",
  "--bg-control-hover",
  "--border-subtle",
  "--border-default",
  "--border-strong",
  "--text-primary",
  "--text-secondary",
  "--text-tertiary",
  "--accent",
  "--accent-hover",
  "--accent-active",
  "--accent-soft",
  "--accent-subtle",
  "--accent-border",
  "--accent-text",
  "--success-bg",
  "--success-border",
  "--success-text",
  "--warn-bg",
  "--warn-border",
  "--warn-text",
  "--danger-bg",
  "--danger-border",
  "--danger-text",
  "--shadow-card",
  "--shadow-nav-active",
  "--shadow-popover",
] as const;

function readHostCssVars(): Record<string, string> {
  const cs = getComputedStyle(document.documentElement);
  const vars: Record<string, string> = {};
  for (const name of FLUENT_CSS_VAR_NAMES) {
    const val = cs.getPropertyValue(name).trim();
    if (val) {
      vars[name] = val;
    }
  }
  return vars;
}

function generateChannelNonce(): string {
  const bytes = new Uint8Array(16);
  crypto.getRandomValues(bytes);
  return Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("");
}

function buildPluginEntryUrl(
  instanceId: string,
  modId: string,
  entry: string,
  nonce: string
): string {
  const base = isTauriEnv()
    ? convertFileSrc("", "rajaplugin").replace(/\/+$/, "")
    : "http://rajaplugin.localhost";
  const safeEntry = entry
    .split("/")
    .map((seg) => encodeURIComponent(seg))
    .join("/");
  return `${base}/${encodeURIComponent(instanceId)}/${encodeURIComponent(modId)}/${safeEntry}?rajaNonce=${encodeURIComponent(nonce)}`;
}

async function copyTextSafe(text: string): Promise<void> {
  try {
    await navigator.clipboard.writeText(text);
    return;
  } catch {
    const ta = document.createElement("textarea");
    ta.value = text;
    ta.style.position = "fixed";
    ta.style.opacity = "0";
    ta.style.pointerEvents = "none";
    document.body.appendChild(ta);
    ta.focus();
    ta.select();
    const ok = document.execCommand("copy");
    document.body.removeChild(ta);
    if (!ok) {
      throw new Error("Failed to copy text to clipboard");
    }
  }
}

export const PluginHostView: React.FC<Props> = ({
  instance,
  plugin,
  theme,
  language,
  gameRunning,
  onDataUpdated,
  notify,
}) => {
  const iframeRef = useRef<HTMLIFrameElement | null>(null);
  const bridgeReadyRef = useRef(false);

  const channelNonce = useMemo(
    () => generateChannelNonce(),
    [instance.id, plugin.modId, plugin.entry]
  );

  const pluginEntryUrl = useMemo(
    () => buildPluginEntryUrl(instance.id, plugin.modId, plugin.entry, channelNonce),
    [instance.id, plugin.modId, plugin.entry, channelNonce]
  );

  const liveRef = useRef({
    instance,
    plugin,
    theme,
    language,
    gameRunning,
    onDataUpdated,
    notify,
  });
  liveRef.current = {
    instance,
    plugin,
    theme,
    language,
    gameRunning,
    onDataUpdated,
    notify,
  };

  const buildFullContext = useCallback(async (): Promise<PluginBridgeContext> => {
    const cur = liveRef.current;
    const baseCtx = isTauriEnv()
      ? await api.pluginGetContext(cur.instance.id, cur.plugin.modId)
      : {
          schemaVersion: 1,
          instanceId: cur.instance.id,
          instanceName: cur.instance.name,
          gameDir: cur.instance.gameDir,
          pluginDir: cur.plugin.pluginDir,
          jarPath: cur.plugin.jarPath,
          modId: cur.plugin.modId,
          modEnabled: cur.plugin.enabled,
          gameRunning: cur.gameRunning,
          lanIp: "127.0.0.1",
        };
    return {
      ...baseCtx,
      modEnabled: cur.plugin.enabled,
      gameRunning: cur.gameRunning,
      theme: cur.theme,
      language: cur.language,
      cssVars: readHostCssVars(),
    };
  }, []);

  const pushContextChange = useCallback(async () => {
    const win = iframeRef.current?.contentWindow;
    if (!win || !bridgeReadyRef.current) return;
    try {
      const ctx = await buildFullContext();
      win.postMessage(
        {
          __rajaPluginRpc: true,
          kind: "event",
          nonce: channelNonce,
          event: "contextChange",
          payload: ctx,
        },
        "*"
      );
    } catch {
      // Ignore transient unmount errors
    }
  }, [buildFullContext, channelNonce]);

  useEffect(() => {
    bridgeReadyRef.current = false;
  }, [channelNonce]);

  useEffect(() => {
    const handleMessage = async (event: MessageEvent) => {
      const iframeWin = iframeRef.current?.contentWindow;
      if (!iframeWin || event.source !== iframeWin) return;
      const msg = event.data;
      if (!msg || typeof msg !== "object" || msg.__rajaPluginRpc !== true) return;
      if (msg.nonce !== channelNonce) return;

      if (msg.kind === "ready") {
        bridgeReadyRef.current = true;
        void pushContextChange();
        return;
      }

      if (msg.kind !== "request" || typeof msg.id !== "number" || typeof msg.method !== "string") {
        return;
      }

      const cur = liveRef.current;
      const params = (msg.params && typeof msg.params === "object" ? msg.params : {}) as Record<
        string,
        unknown
      >;

      const respond = (ok: boolean, resultOrError: unknown) => {
        const target = iframeRef.current?.contentWindow;
        if (!target) return;
        target.postMessage(
          ok
            ? {
                __rajaPluginRpc: true,
                kind: "response",
                nonce: channelNonce,
                id: msg.id,
                method: msg.method,
                ok: true,
                result: resultOrError,
              }
            : {
                __rajaPluginRpc: true,
                kind: "response",
                nonce: channelNonce,
                id: msg.id,
                method: msg.method,
                ok: false,
                error: String(resultOrError),
              },
          "*"
        );
      };

      try {
        switch (msg.method) {
          case "getContext": {
            const ctx = await buildFullContext();
            respond(true, ctx);
            break;
          }
          case "readDataFile": {
            const relPath = String(params.relPath ?? "");
            const content = await api.pluginReadDataFile(
              cur.instance.id,
              cur.plugin.modId,
              relPath
            );
            respond(true, content);
            break;
          }
          case "writeDataFile": {
            const relPath = String(params.relPath ?? "");
            const content = String(params.content ?? "");
            await api.pluginWriteDataFile(
              cur.instance.id,
              cur.plugin.modId,
              relPath,
              content
            );
            respond(true, null);
            break;
          }
          case "listTables": {
            const tables = await api.pluginListLocalTables(
              cur.instance.id,
              cur.plugin.modId
            );
            respond(true, tables);
            break;
          }
          case "httpRequest": {
            const req: PluginHttpRequest = {
              url: String(params.url ?? ""),
              method: params.method ? String(params.method) : undefined,
              headers:
                params.headers && typeof params.headers === "object"
                  ? (params.headers as Record<string, string>)
                  : undefined,
              body: params.body,
              timeoutMs:
                typeof params.timeoutMs === "number" ? params.timeoutMs : undefined,
            };
            const res = await api.pluginHttpRequest(
              cur.instance.id,
              cur.plugin.modId,
              req
            );
            respond(true, res);
            break;
          }
          case "openExternal": {
            if (!cur.plugin.permissions.includes("open-url")) {
              throw new Error(
                `Plugin '${cur.plugin.pluginId}' is missing required permission 'open-url'`
              );
            }
            const rawUrl = String(params.url ?? "").trim();
            const parsed = new URL(rawUrl);
            if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
              throw new Error(`Blocked external URL protocol: ${parsed.protocol}`);
            }
            if (isTauriEnv()) {
              await openUrl(parsed.toString());
            } else {
              window.open(parsed.toString(), "_blank", "noopener,noreferrer");
            }
            respond(true, null);
            break;
          }
          case "copyText": {
            if (!cur.plugin.permissions.includes("clipboard")) {
              throw new Error(
                `Plugin '${cur.plugin.pluginId}' is missing required permission 'clipboard'`
              );
            }
            await copyTextSafe(String(params.text ?? ""));
            respond(true, null);
            break;
          }
          case "notify": {
            cur.notify(String(params.message ?? ""), Boolean(params.isError));
            respond(true, null);
            break;
          }
          case "setModEnabled": {
            const enabled = Boolean(params.enabled);
            const nextData = await api.pluginSetModEnabled(
              cur.instance.id,
              cur.plugin.modId,
              enabled
            );
            cur.onDataUpdated(nextData);
            respond(true, enabled);
            break;
          }
          default:
            respond(false, `Unknown host bridge method: ${msg.method}`);
        }
      } catch (err) {
        respond(false, err instanceof Error ? err.message : String(err));
      }
    };

    window.addEventListener("message", handleMessage);
    return () => window.removeEventListener("message", handleMessage);
  }, [buildFullContext, channelNonce, pushContextChange]);

  // Push live context whenever theme, language, gameRunning, or modEnabled updates
  useEffect(() => {
    void pushContextChange();
  }, [theme, language, gameRunning, plugin.enabled, pushContextChange]);

  const title =
    plugin.name[language] ||
    plugin.name.en ||
    Object.values(plugin.name)[0] ||
    plugin.pluginId;

  return (
    <div className="h-full w-full bg-[var(--bg-canvas)]">
      <iframe
        ref={iframeRef}
        src={pluginEntryUrl}
        title={title}
        sandbox="allow-scripts allow-forms allow-downloads"
        className="w-full h-full border-0 block bg-[var(--bg-canvas)]"
      />
    </div>
  );
};
