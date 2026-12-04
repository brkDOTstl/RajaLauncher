import React, { useEffect, useState } from "react";
import {
  Monitor,
  Volume2,
  User,
  Sparkles,
  Save,
  RefreshCw,
  RotateCcw,
  ShieldCheck,
  AlertTriangle,
} from "lucide-react";
import { api } from "../api";
import { PageHeader, SettingsRow, SignedIntInput, ToggleSwitch } from "../components/ui";
import { RESOLUTION_PRESETS } from "../data/presets";
import type { Translations } from "../i18n";
import type { GameInstance, GameScanResult } from "../types";

interface Props {
  t: Translations;
  instance: GameInstance;
  scan: GameScanResult | null;
  activePlayerId: string;
  onSelectPlayer: (id: string) => void;
  onSysConfigUpdated: () => Promise<void>;
  notify: (msg: string, isError?: boolean) => void;
}

type SubTab = "display" | "audio" | "player" | "extra";

export const SettingsView: React.FC<Props> = ({
  t,
  instance,
  scan,
  activePlayerId,
  onSelectPlayer,
  onSysConfigUpdated,
  notify,
}) => {
  const [subTab, setSubTab] = useState<SubTab>("display");
  const [sysRaw, setSysRaw] = useState<Record<string, any>>({});
  const [hasEd, setHasEd] = useState(false);
  const [playerRaw, setPlayerRaw] = useState<Record<string, any>>({});
  const [audioDevices, setAudioDevices] = useState<string[]>([]);
  const [saving, setSaving] = useState(false);

  const loadAll = async () => {
    try {
      const sys = await api.readSysConfig(instance.gameDir);
      setSysRaw(sys.raw || {});
      setHasEd(sys.hasEndlessDreamFields);
      const devs = await api.listAudioDevices();
      setAudioDevices(devs);
    } catch (e) {
      notify(String(e), true);
    }
  };

  useEffect(() => {
    loadAll();
  }, [instance.gameDir]);

  useEffect(() => {
    if (!activePlayerId) return;
    api
      .readPlayerConfig(instance.gameDir, activePlayerId)
      .then((res) => setPlayerRaw(res.raw || {}))
      .catch((e) => notify(String(e), true));
  }, [instance.gameDir, activePlayerId]);

  const setSysField = (key: string, val: any) => {
    setSysRaw((prev) => ({ ...prev, [key]: val }));
  };

  const setAudioField = (key: string, val: any) => {
    setSysRaw((prev) => ({
      ...prev,
      audio: { ...(prev.audio || {}), [key]: val },
    }));
  };

  const setPlayerField = (key: string, val: any) => {
    setPlayerRaw((prev) => ({ ...prev, [key]: val }));
  };

  const refreshDevices = async () => {
    const devs = await api.listAudioDevices();
    setAudioDevices(devs);
  };

  const handleSave = async () => {
    setSaving(true);
    try {
      const audio = sysRaw.audio || {};
      const sysPatch: Record<string, any> = {
        playername: activePlayerId || sysRaw.playername,
        displaymode: sysRaw.displaymode ?? "WINDOW",
        resolution: sysRaw.resolution ?? "FULLHD",
        useResolution: Boolean(sysRaw.useResolution ?? true),
        windowWidth: Number(sysRaw.windowWidth ?? 1920),
        windowHeight: Number(sysRaw.windowHeight ?? 1080),
        vsync: Boolean(sysRaw.vsync ?? false),
        maxFramePerSecond: Number(sysRaw.maxFramePerSecond ?? 0),
        bga: Number(sysRaw.bga ?? 0),
        bgaExpand: Number(sysRaw.bgaExpand ?? 1),
        folderlamp: Boolean(sysRaw.folderlamp ?? true),
        useDiscordRPC: Boolean(sysRaw.useDiscordRPC ?? false),
        setClipboardScreenshot: Boolean(sysRaw.setClipboardScreenshot ?? false),
        audio: {
          driver: audio.driver ?? "PortAudio",
          driverName: audio.driverName ?? "",
          deviceBufferSize: Number(audio.deviceBufferSize ?? 384),
          sampleRate: Number(audio.sampleRate ?? 48000),
          deviceSimultaneousSources: Number(audio.deviceSimultaneousSources ?? 128),
          systemvolume: Number(audio.systemvolume ?? 0.5),
          keyvolume: Number(audio.keyvolume ?? 0.5),
          bgvolume: Number(audio.bgvolume ?? 0.5),
          ...(audio.normalizeVolume !== undefined
            ? { normalizeVolume: Boolean(audio.normalizeVolume) }
            : {}),
        },
      };

      for (const k of [
        "skipDecideScreen",
        "enableHttp",
        "downloadSource",
        "defaultDownloadURL",
        "downloadDirectory",
        "useObsWs",
        "obsWsHost",
        "obsWsPort",
      ]) {
        if (sysRaw[k] !== undefined) {
          sysPatch[k] = sysRaw[k];
        }
      }

      const updatedSys = await api.saveSysConfig(instance.gameDir, sysPatch);
      setSysRaw(updatedSys.raw);
      setHasEd(updatedSys.hasEndlessDreamFields);

      if (activePlayerId && Object.keys(playerRaw).length > 0) {
        const playerPatch: Record<string, any> = {
          name: playerRaw.name ?? activePlayerId,
          judgetiming: Number(playerRaw.judgetiming ?? 0),
          notesDisplayTimingAutoAdjust: Boolean(
            playerRaw.notesDisplayTimingAutoAdjust ?? false
          ),
          lnmode: Number(playerRaw.lnmode ?? 0),
          gaugeAutoShift: Number(playerRaw.gaugeAutoShift ?? 0),
          misslayerDuration: Number(playerRaw.misslayerDuration ?? 500),
          exitPressDuration: Number(playerRaw.exitPressDuration ?? 1000),
        };
        const updatedPlayer = await api.savePlayerConfig(
          instance.gameDir,
          activePlayerId,
          playerPatch
        );
        setPlayerRaw(updatedPlayer.raw);
      }

      await onSysConfigUpdated();
      notify(t.app.saved);
    } catch (e) {
      notify(String(e), true);
    } finally {
      setSaving(false);
    }
  };

  const handleRestoreBak = async () => {
    try {
      const count = await api.restoreSysConfigBak(instance.gameDir);
      await loadAll();
      await onSysConfigUpdated();
      notify(`${t.settings.restoredMsg}${count}`);
    } catch (e) {
      notify(String(e), true);
    }
  };

  const audio = sysRaw.audio || {};
  const currentDevice = String(audio.driverName || "");
  const deviceOptions =
    currentDevice && !audioDevices.includes(currentDevice)
      ? [currentDevice, ...audioDevices]
      : audioDevices;

  return (
    <div className="h-full overflow-y-auto">
      <div className="max-w-[920px] mx-auto px-6 py-5 space-y-5">
        <PageHeader
          title={t.settings.title}
          subtitle={t.settings.subtitle}
          actions={
            <button
              onClick={handleSave}
              disabled={saving}
              className="fluent-btn-primary h-9 px-4 rounded-[7px] text-[13px] font-medium flex items-center gap-1.5 disabled:opacity-40"
            >
              <Save className="w-4 h-4" />
              {t.settings.saveChanges}
            </button>
          }
        />

        {/* InfoBar: Endless Dream status */}
        <div
          className={`rounded-[8px] border px-3.5 py-2.5 flex flex-wrap items-center justify-between gap-3 text-[12px] ${
            hasEd
              ? "bg-[var(--accent-soft)] border-[var(--accent-border)] text-[var(--accent-text)]"
              : "bg-[var(--warn-bg)] border-[var(--warn-border)] text-[var(--warn-text)]"
          }`}
        >
          <div className="flex items-center gap-2 font-medium">
            {hasEd ? (
              <ShieldCheck className="w-4 h-4 shrink-0" />
            ) : (
              <AlertTriangle className="w-4 h-4 shrink-0" />
            )}
            <span>{hasEd ? t.settings.edDetected : t.settings.edMissing}</span>
          </div>
          {scan?.hasConfigBackup && (
            <button
              onClick={handleRestoreBak}
              className="fluent-btn-secondary h-7 px-2.5 rounded-[6px] text-[12px] font-medium flex items-center gap-1.5"
            >
              <RotateCcw className="w-3.5 h-3.5" />
              {t.settings.restoreBak}
            </button>
          )}
        </div>

        {/* Segmented Control Tabs */}
        <div className="inline-flex p-1 rounded-[9px] bg-[var(--bg-sidebar)] border border-[var(--border-subtle)] gap-0.5">
          {(
            [
              ["display", t.settings.tabDisplay, Monitor],
              ["audio", t.settings.tabAudio, Volume2],
              ["player", t.settings.tabPlayer, User],
              ["extra", t.settings.tabExtra, Sparkles],
            ] as const
          ).map(([id, label, Icon]) => {
            const active = subTab === id;
            return (
              <button
                key={id}
                onClick={() => setSubTab(id)}
                className={`px-3.5 py-1.5 rounded-[7px] text-[12px] font-medium flex items-center gap-1.5 transition ${
                  active
                    ? "bg-[var(--bg-surface)] text-[var(--text-primary)] shadow-[var(--shadow-nav-active)]"
                    : "text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                }`}
              >
                <Icon
                  className={`w-3.5 h-3.5 ${
                    active ? "text-[var(--accent)]" : "text-[var(--text-tertiary)]"
                  }`}
                />
                {label}
              </button>
            );
          })}
        </div>

        {/* Display Tab — authentic WinUI 3 SettingsCard stack */}
        {subTab === "display" && (
          <div className="space-y-2">
            <SettingsRow
              title={t.settings.displayMode}
              control={
                <select
                  value={sysRaw.displaymode ?? "WINDOW"}
                  onChange={(e) => setSysField("displaymode", e.target.value)}
                  className="fluent-input h-8 px-2.5 text-[12px] w-52"
                >
                  <option value="WINDOW">{t.settings.modeWindow}</option>
                  <option value="BORDERLESS">{t.settings.modeBorderless}</option>
                  <option value="FULLSCREEN">{t.settings.modeFullscreen}</option>
                </select>
              }
            />
            <SettingsRow
              title={t.settings.resolutionPreset}
              description={t.settings.useResolution}
              control={
                <div className="flex items-center gap-3">
                  <ToggleSwitch
                    checked={Boolean(sysRaw.useResolution ?? true)}
                    onChange={(v) => setSysField("useResolution", v)}
                  />
                  <select
                    value={sysRaw.resolution ?? "FULLHD"}
                    onChange={(e) => setSysField("resolution", e.target.value)}
                    className="fluent-input h-8 px-2.5 text-[12px] w-36"
                  >
                    {RESOLUTION_PRESETS.map((r) => (
                      <option key={r} value={r}>
                        {r}
                      </option>
                    ))}
                  </select>
                </div>
              }
            />
            <SettingsRow
              title={`${t.settings.windowWidth} × ${t.settings.windowHeight}`}
              control={
                <div className="flex items-center gap-2">
                  <input
                    type="number"
                    value={sysRaw.windowWidth ?? 1920}
                    onChange={(e) =>
                      setSysField("windowWidth", Number(e.target.value))
                    }
                    className="fluent-input h-8 px-2.5 text-[12px] w-24 tabular-nums"
                  />
                  <span className="text-[var(--text-tertiary)] text-xs">×</span>
                  <input
                    type="number"
                    value={sysRaw.windowHeight ?? 1080}
                    onChange={(e) =>
                      setSysField("windowHeight", Number(e.target.value))
                    }
                    className="fluent-input h-8 px-2.5 text-[12px] w-24 tabular-nums"
                  />
                </div>
              }
            />
            <SettingsRow
              title={t.settings.maxFps}
              control={
                <input
                  type="number"
                  min={0}
                  value={sysRaw.maxFramePerSecond ?? 0}
                  onChange={(e) =>
                    setSysField("maxFramePerSecond", Number(e.target.value))
                  }
                  className="fluent-input h-8 px-2.5 text-[12px] w-28 tabular-nums"
                />
              }
            />
            <SettingsRow
              title={t.settings.bgaMode}
              control={
                <select
                  value={sysRaw.bga ?? 0}
                  onChange={(e) => setSysField("bga", Number(e.target.value))}
                  className="fluent-input h-8 px-2.5 text-[12px] w-48"
                >
                  <option value={0}>{t.settings.bgaOn}</option>
                  <option value={1}>{t.settings.bgaAuto}</option>
                  <option value={2}>{t.settings.bgaOff}</option>
                </select>
              }
            />
            <SettingsRow
              title={t.settings.bgaExpand}
              control={
                <select
                  value={sysRaw.bgaExpand ?? 1}
                  onChange={(e) => setSysField("bgaExpand", Number(e.target.value))}
                  className="fluent-input h-8 px-2.5 text-[12px] w-52"
                >
                  <option value={0}>{t.settings.bgaExpandFull}</option>
                  <option value={1}>{t.settings.bgaExpandAspect}</option>
                  <option value={2}>{t.settings.bgaExpandOff}</option>
                </select>
              }
            />
            <SettingsRow
              title={t.settings.vsync}
              control={
                <ToggleSwitch
                  checked={Boolean(sysRaw.vsync)}
                  onChange={(v) => setSysField("vsync", v)}
                />
              }
            />
            <SettingsRow
              title={t.settings.folderLamp}
              control={
                <ToggleSwitch
                  checked={Boolean(sysRaw.folderlamp ?? true)}
                  onChange={(v) => setSysField("folderlamp", v)}
                />
              }
            />
            <SettingsRow
              title={t.settings.discordRpc}
              control={
                <ToggleSwitch
                  checked={Boolean(sysRaw.useDiscordRPC)}
                  onChange={(v) => setSysField("useDiscordRPC", v)}
                />
              }
            />
            <SettingsRow
              title={t.settings.clipboardShot}
              control={
                <ToggleSwitch
                  checked={Boolean(sysRaw.setClipboardScreenshot)}
                  onChange={(v) => setSysField("setClipboardScreenshot", v)}
                />
              }
            />
          </div>
        )}

        {/* Audio Tab */}
        {subTab === "audio" && (
          <div className="space-y-2">
            <SettingsRow
              title={t.settings.audioDriver}
              control={
                <select
                  value={audio.driver ?? "PortAudio"}
                  onChange={(e) => setAudioField("driver", e.target.value)}
                  className="fluent-input h-8 px-2.5 text-[12px] w-64"
                >
                  <option value="PortAudio">PortAudio (WASAPI / ASIO / DirectSound)</option>
                  <option value="OpenAL">OpenAL</option>
                  <option value="ASIO">ASIO</option>
                  <option value="Audalay">Audalay / Direct</option>
                </select>
              }
            />
            <SettingsRow
              title={t.settings.audioDevice}
              control={
                <div className="flex items-center gap-1.5">
                  <select
                    value={currentDevice}
                    onChange={(e) => setAudioField("driverName", e.target.value)}
                    className="fluent-input h-8 px-2.5 text-[12px] w-64"
                  >
                    <option value="">Default</option>
                    {deviceOptions.map((d) => (
                      <option key={d} value={d}>
                        {d}
                      </option>
                    ))}
                  </select>
                  <button
                    onClick={refreshDevices}
                    title={t.settings.refreshDevices}
                    className="fluent-btn-secondary w-8 h-8 rounded-[6px] flex items-center justify-center text-[var(--text-secondary)]"
                  >
                    <RefreshCw className="w-3.5 h-3.5" />
                  </button>
                </div>
              }
            />
            <SettingsRow
              title={t.settings.bufferSize}
              control={
                <input
                  type="number"
                  step={32}
                  value={audio.deviceBufferSize ?? 384}
                  onChange={(e) =>
                    setAudioField("deviceBufferSize", Number(e.target.value))
                  }
                  className="fluent-input h-8 px-2.5 text-[12px] w-28 tabular-nums"
                />
              }
            />
            <SettingsRow
              title={t.settings.sampleRate}
              control={
                <select
                  value={audio.sampleRate ?? 48000}
                  onChange={(e) =>
                    setAudioField("sampleRate", Number(e.target.value))
                  }
                  className="fluent-input h-8 px-2.5 text-[12px] w-32 tabular-nums"
                >
                  <option value={44100}>44100 Hz</option>
                  <option value={48000}>48000 Hz</option>
                  <option value={96000}>96000 Hz</option>
                </select>
              }
            />
            <SettingsRow
              title={t.settings.simultaneous}
              control={
                <input
                  type="number"
                  value={audio.deviceSimultaneousSources ?? 128}
                  onChange={(e) =>
                    setAudioField(
                      "deviceSimultaneousSources",
                      Number(e.target.value)
                    )
                  }
                  className="fluent-input h-8 px-2.5 text-[12px] w-28 tabular-nums"
                />
              }
            />
            <SettingsRow
              title={t.settings.normalizeVol}
              control={
                <ToggleSwitch
                  checked={Boolean(audio.normalizeVolume ?? false)}
                  onChange={(v) => setAudioField("normalizeVolume", v)}
                />
              }
            />

            {/* Volume Mixer Card */}
            <div className="surface-card p-4 grid grid-cols-1 md:grid-cols-3 gap-5">
              {(
                [
                  ["systemvolume", t.settings.volSystem],
                  ["keyvolume", t.settings.volKey],
                  ["bgvolume", t.settings.volBg],
                ] as const
              ).map(([k, label]) => {
                const v = Number(audio[k] ?? 0.5);
                return (
                  <div key={k} className="space-y-1.5">
                    <div className="flex justify-between text-[12px]">
                      <span className="font-medium text-[var(--text-secondary)]">
                        {label}
                      </span>
                      <span className="font-mono font-semibold text-[var(--accent-text)] tabular-nums">
                        {Math.round(v * 100)}%
                      </span>
                    </div>
                    <input
                      type="range"
                      min={0}
                      max={1}
                      step={0.01}
                      value={v}
                      onChange={(e) => setAudioField(k, Number(e.target.value))}
                      className="w-full accent-[var(--accent)]"
                    />
                  </div>
                );
              })}
            </div>
          </div>
        )}

        {/* Player Tab */}
        {subTab === "player" && (
          <div className="space-y-2">
            <SettingsRow
              title={t.settings.playerSelect}
              control={
                <select
                  value={activePlayerId}
                  onChange={(e) => onSelectPlayer(e.target.value)}
                  className="fluent-input h-8 px-2.5 text-[12px] w-56"
                >
                  {(scan?.players || []).map((p) => (
                    <option key={p.id} value={p.id}>
                      {p.name} ({p.id})
                    </option>
                  ))}
                </select>
              }
            />
            <SettingsRow
              title={t.settings.playerDisplayName}
              control={
                <input
                  value={playerRaw.name ?? ""}
                  onChange={(e) => setPlayerField("name", e.target.value)}
                  className="fluent-input h-8 px-2.5 text-[12px] w-56"
                />
              }
            />
            <SettingsRow
              title={t.settings.judgeTiming}
              control={
                <SignedIntInput
                  value={Number(playerRaw.judgetiming ?? 0)}
                  onChange={(v) => setPlayerField("judgetiming", v)}
                  className="fluent-input h-8 px-2.5 text-[12px] w-28 font-mono text-right tabular-nums"
                />
              }
            />
            <SettingsRow
              title={t.settings.autoAdjustTiming}
              control={
                <ToggleSwitch
                  checked={Boolean(playerRaw.notesDisplayTimingAutoAdjust ?? false)}
                  onChange={(v) =>
                    setPlayerField("notesDisplayTimingAutoAdjust", v)
                  }
                />
              }
            />
            <SettingsRow
              title={t.settings.lnMode}
              control={
                <select
                  value={playerRaw.lnmode ?? 0}
                  onChange={(e) =>
                    setPlayerField("lnmode", Number(e.target.value))
                  }
                  className="fluent-input h-8 px-2.5 text-[12px] w-56"
                >
                  <option value={0}>{t.settings.lnMode0}</option>
                  <option value={1}>{t.settings.lnMode1}</option>
                  <option value={2}>{t.settings.lnMode2}</option>
                </select>
              }
            />
            <SettingsRow
              title={t.settings.gaugeAutoShift}
              control={
                <select
                  value={playerRaw.gaugeAutoShift ?? 0}
                  onChange={(e) =>
                    setPlayerField("gaugeAutoShift", Number(e.target.value))
                  }
                  className="fluent-input h-8 px-2.5 text-[12px] w-56"
                >
                  <option value={0}>{t.settings.gaugeShiftNone}</option>
                  <option value={1}>{t.settings.gaugeShiftContinue}</option>
                  <option value={2}>{t.settings.gaugeShiftSurrender}</option>
                  <option value={3}>{t.settings.gaugeShiftBest}</option>
                  <option value={4}>{t.settings.gaugeShiftSelect}</option>
                </select>
              }
            />
            <SettingsRow
              title={t.settings.missLayerDuration}
              control={
                <input
                  type="number"
                  value={playerRaw.misslayerDuration ?? 500}
                  onChange={(e) =>
                    setPlayerField("misslayerDuration", Number(e.target.value))
                  }
                  className="fluent-input h-8 px-2.5 text-[12px] w-28 tabular-nums"
                />
              }
            />
            <SettingsRow
              title={t.settings.exitPressDuration}
              control={
                <input
                  type="number"
                  value={playerRaw.exitPressDuration ?? 1000}
                  onChange={(e) =>
                    setPlayerField("exitPressDuration", Number(e.target.value))
                  }
                  className="fluent-input h-8 px-2.5 text-[12px] w-28 tabular-nums"
                />
              }
            />
          </div>
        )}

        {/* Endless Dream / Extra Tab */}
        {subTab === "extra" && (
          <div className="space-y-2">
            <SettingsRow
              title={t.settings.skipDecide}
              control={
                <ToggleSwitch
                  checked={Boolean(sysRaw.skipDecideScreen ?? false)}
                  onChange={(v) => setSysField("skipDecideScreen", v)}
                />
              }
            />
            <SettingsRow
              title={t.settings.enableHttp}
              control={
                <ToggleSwitch
                  checked={Boolean(sysRaw.enableHttp ?? false)}
                  onChange={(v) => setSysField("enableHttp", v)}
                />
              }
            />
            <SettingsRow
              title={t.settings.downloadSource}
              control={
                <input
                  value={sysRaw.downloadSource ?? ""}
                  onChange={(e) => setSysField("downloadSource", e.target.value)}
                  placeholder="ginger"
                  className="fluent-input h-8 px-2.5 text-[12px] font-mono w-56"
                />
              }
            />
            <SettingsRow
              title={t.settings.downloadUrl}
              control={
                <input
                  value={sysRaw.defaultDownloadURL ?? ""}
                  onChange={(e) =>
                    setSysField("defaultDownloadURL", e.target.value)
                  }
                  placeholder="https://gingerrush.com/download/package/%s"
                  className="fluent-input h-8 px-2.5 text-[12px] font-mono w-80"
                />
              }
            />
            <SettingsRow
              title={t.settings.downloadDir}
              control={
                <input
                  value={sysRaw.downloadDirectory ?? "http_download"}
                  onChange={(e) =>
                    setSysField("downloadDirectory", e.target.value)
                  }
                  className="fluent-input h-8 px-2.5 text-[12px] font-mono w-56"
                />
              }
            />
            <SettingsRow
              title={t.settings.obsEnable}
              control={
                <ToggleSwitch
                  checked={Boolean(sysRaw.useObsWs ?? false)}
                  onChange={(v) => setSysField("useObsWs", v)}
                />
              }
            />
            <SettingsRow
              title={`${t.settings.obsHost} : ${t.settings.obsPort}`}
              control={
                <div className="flex items-center gap-2">
                  <input
                    value={sysRaw.obsWsHost ?? "localhost"}
                    onChange={(e) => setSysField("obsWsHost", e.target.value)}
                    className="fluent-input h-8 px-2.5 text-[12px] font-mono w-40"
                  />
                  <input
                    type="number"
                    value={sysRaw.obsWsPort ?? 4455}
                    onChange={(e) =>
                      setSysField("obsWsPort", Number(e.target.value))
                    }
                    className="fluent-input h-8 px-2.5 text-[12px] font-mono w-24 tabular-nums"
                  />
                </div>
              }
            />
          </div>
        )}
      </div>
    </div>
  );
};
