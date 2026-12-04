import React, { useEffect, useRef, useState } from "react";
import { Trash2, Copy, RefreshCw, FileText } from "lucide-react";
import { api } from "../api";
import { PageHeader } from "../components/ui";
import type { Translations } from "../i18n";
import type { GameInstance, LogLineEvent } from "../types";

interface Props {
  t: Translations;
  instance: GameInstance;
  logs: LogLineEvent[];
  onClearLogs: () => void;
  notify: (msg: string, isError?: boolean) => void;
}

const LEVEL_COLOR: Record<string, string> = {
  info: "text-[var(--accent-text)]",
  stdout: "text-[var(--text-primary)]",
  stderr: "text-[var(--warn-text)]",
  warn: "text-[var(--warn-text)]",
  error: "text-[var(--danger-text)]",
};

export const LogsView: React.FC<Props> = ({
  t,
  instance,
  logs,
  onClearLogs,
  notify,
}) => {
  const [mode, setMode] = useState<"live" | "files">("live");
  const [logFiles, setLogFiles] = useState<string[]>([]);
  const [selectedFile, setSelectedFile] = useState("");
  const [fileContent, setFileContent] = useState("");
  const endRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (mode === "live") {
      endRef.current?.scrollIntoView({ behavior: "smooth" });
    }
  }, [logs, mode]);

  const refreshFiles = async () => {
    const files = await api.listLogFiles(instance.gameDir);
    setLogFiles(files);
    if (files.length > 0 && !files.includes(selectedFile)) {
      setSelectedFile(files[0]);
    }
  };

  useEffect(() => {
    if (mode === "files") {
      refreshFiles();
    }
  }, [mode, instance.gameDir]);

  useEffect(() => {
    if (mode !== "files" || !selectedFile) return;
    api
      .readGameLogFile(instance.gameDir, selectedFile)
      .then(setFileContent)
      .catch((e) => notify(String(e), true));
  }, [mode, selectedFile, instance.gameDir]);

  const copyAll = async () => {
    const text =
      mode === "live"
        ? logs
            .map((l) => `[${l.timestamp}] [${l.level.toUpperCase()}] ${l.text}`)
            .join("\n")
        : fileContent;
    await navigator.clipboard.writeText(text);
    notify(t.app.saved);
  };

  return (
    <div className="flex flex-col h-full max-w-[1040px] mx-auto px-6 py-5 space-y-4">
      <PageHeader
        title={t.logs.title}
        subtitle={t.logs.subtitle}
        actions={
          <>
            <div className="inline-flex p-0.5 rounded-[8px] bg-[var(--bg-sidebar)] border border-[var(--border-subtle)]">
              <button
                onClick={() => setMode("live")}
                className={`px-3 py-1 rounded-[6px] text-[12px] font-medium transition ${
                  mode === "live"
                    ? "bg-[var(--bg-surface)] text-[var(--text-primary)] shadow-[var(--shadow-nav-active)]"
                    : "text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                }`}
              >
                {t.logs.liveTab} ({logs.length})
              </button>
              <button
                onClick={() => setMode("files")}
                className={`px-3 py-1 rounded-[6px] text-[12px] font-medium transition ${
                  mode === "files"
                    ? "bg-[var(--bg-surface)] text-[var(--text-primary)] shadow-[var(--shadow-nav-active)]"
                    : "text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                }`}
              >
                {t.logs.filesTab}
              </button>
            </div>

            <button
              onClick={copyAll}
              className="fluent-btn-secondary h-8 px-2.5 rounded-[6px] text-[12px] font-medium flex items-center gap-1.5"
            >
              <Copy className="w-3.5 h-3.5" />
              {t.logs.copy}
            </button>

            {mode === "live" ? (
              <button
                onClick={onClearLogs}
                className="fluent-btn-secondary h-8 px-2.5 rounded-[6px] text-[12px] font-medium flex items-center gap-1.5"
              >
                <Trash2 className="w-3.5 h-3.5" />
                {t.logs.clear}
              </button>
            ) : (
              <button
                onClick={refreshFiles}
                className="fluent-btn-secondary h-8 px-2.5 rounded-[6px] text-[12px] font-medium flex items-center gap-1.5"
              >
                <RefreshCw className="w-3.5 h-3.5" />
                {t.logs.refresh}
              </button>
            )}
          </>
        }
      />

      {mode === "files" && (
        <div className="flex flex-wrap gap-1.5">
          {logFiles.map((f) => (
            <button
              key={f}
              onClick={() => setSelectedFile(f)}
              className={`px-2.5 py-1 rounded-[6px] text-[12px] font-mono border flex items-center gap-1.5 transition ${
                selectedFile === f
                  ? "bg-[var(--accent-soft)] border-[var(--accent-border)] text-[var(--accent-text)] font-medium"
                  : "bg-[var(--bg-surface)] border-[var(--border-subtle)] text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
              }`}
            >
              <FileText className="w-3 h-3" />
              {f}
            </button>
          ))}
        </div>
      )}

      <div className="flex-1 surface-card p-4 overflow-y-auto font-mono text-[12px] leading-5 bg-[var(--bg-surface)]">
        {mode === "live" ? (
          logs.length === 0 ? (
            <div className="h-full flex items-center justify-center text-[var(--text-tertiary)] font-sans text-[13px]">
              {t.logs.emptyLive}
            </div>
          ) : (
            <div className="space-y-0.5">
              {logs.map((l, i) => (
                <div key={i} className="break-all">
                  <span className="text-[var(--text-tertiary)] mr-2 tabular-nums">
                    [{l.timestamp}]
                  </span>
                  <span className={LEVEL_COLOR[l.level] || "text-[var(--text-primary)]"}>
                    {l.text}
                  </span>
                </div>
              ))}
              <div ref={endRef} />
            </div>
          )
        ) : (
          <pre className="text-[var(--text-secondary)] whitespace-pre-wrap break-all">
            {fileContent || "—"}
          </pre>
        )}
      </div>
    </div>
  );
};
