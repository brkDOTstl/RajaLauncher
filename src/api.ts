import { invoke } from "@tauri-apps/api/core";
import {
  DEFAULT_FALLBACK_CORE_CAPABILITIES,
  type BundledRuntimeStatusResult,
  type CoreJarCapabilities,
  type EnhancedApplyResult,
  EnhancedAssetUrls,
  EnhancedManifest,
  EnhancedUpdateCheckResult,
  EnhancedUpdatePlan,
  EverythingStatus,
  GameInstance,
  GameScanResult,
  GameStateEvent,
  type InstalledEnhancedState,
  type InstanceUpdateChannel,
  IrAccountEntry,
  IrLoginTestResult,
  JavaRuntimeInfo,
  LauncherData,
  LauncherManifest,
  LauncherSelfUpdateResult,
  LauncherUpdateCheckResult,
  LocalTableInfo,
  ModAgentConfig,
  type ModFeedSource,
  type ModFeedsCheckResult,
  type ModInstallResult,
  OfflineEnhancedInspectResult,
  PlayerConfigPayload,
  PlayerProfileSummary,
  PluginContextPayload,
  PluginHttpRequest,
  PluginHttpResponse,
  PluginUiDescriptor,
  RollbackResult,
  SkinDetailPayload,
  SkinListItem,
  SkinPropertyValues,
  SkinSlotConfig,
  SongDbStats,
  SongScanSummary,
  StandaloneRuntimeInstallResult,
  SysConfigPayload,
  TableEntryInfo,
  TableUpdateBatchResult,
  TableUpdateCheckResult,
  ToolboxActionResult,
  ZgcProbeResult,
} from "./types";

export function isTauriEnv(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

// Dev-only in-browser preview state (never used inside the actual Tauri desktop app)
let mockData: LauncherData = {
  language: null,
  activeInstanceId: "demo-1",
  globalCustomJavaPath: null,
  instances: [
    {
      id: "demo-1",
      name: "beatoraja",
      gameDir: "C:\\Games\\beatoraja",
      selectedCoreJar: "lr2oraja-0.8.8-endlessdream-windows-pre0.4.1.jar",
      runtimeMode: "bundled",
      customJavaPath: null,
      jvmMaxMemMb: 2048,
      jvmExtraArgs: "-XX:+UseG1GC",
      processPriority: "above_normal",
      protectConfig: true,
      gcPreset: "default",
      wasapiMode: "off",
      windowsRawKeyboard: false,
      audioDiagnostics: false,
      mods: [
        {
          id: "auto:agent/cytusraja-agent.jar",
          name: "cytusraja-agent",
          jarPath: "agent/cytusraja-agent.jar",
          enabled: false,
          agentArgs: "",
          extraClasspath: [],
          extraJvmArgs: [],
          preLaunchCmd: "",
          killCompanionOnExit: true,
          premainClass: "bms.player.beatoraja.play.CytusAgent",
          version: null,
          description: "Premain: bms.player.beatoraja.play.CytusAgent",
          autoDiscovered: true,
        },
        {
          id: "auto:lumi/lumi-agent.jar",
          name: "lumi-agent",
          jarPath: "lumi/lumi-agent.jar",
          enabled: true,
          agentArgs: "",
          extraClasspath: ["lumi/byte-buddy.jar"],
          extraJvmArgs: [],
          preLaunchCmd: "python C:\\Games\\beatoraja\\lumi\\lumi_driver.py",
          killCompanionOnExit: true,
          premainClass: "lumiraja.LumiAgent",
          version: null,
          description: "Premain: lumiraja.LumiAgent",
          autoDiscovered: true,
        },
        {
          id: "auto:osuskin/system/osuraja-skin-compat.jar",
          name: "Osuraja Skin Compatibility Agent",
          jarPath: "osuskin/system/osuraja-skin-compat.jar",
          enabled: true,
          agentArgs: "",
          extraClasspath: [],
          extraJvmArgs: [],
          preLaunchCmd: "",
          killCompanionOnExit: true,
          premainClass: "osuraja.skincompat.SkinCompatAgent",
          version: "0.0.119",
          description: "Premain: osuraja.skincompat.SkinCompatAgent",
          autoDiscovered: true,
        },
      ],
      enabledIrPaths: ["ir/bms_ir_ed_0.0.78.jar", "ir/minir-600.jar"],
      extraIrDirs: [],
      presets: [
        {
          id: "p1",
          name: "Daily ED + Lumi",
          coreJar: "lr2oraja-0.8.8-endlessdream-windows-pre0.4.1.jar",
          enabledModIds: ["auto:lumi/lumi-agent.jar"],
          enabledIrPaths: ["ir/bms_ir_ed_0.0.78.jar", "ir/minir-600.jar"],
          jvmMaxMemMb: 2048,
          jvmExtraArgs: "-XX:+UseG1GC",
          processPriority: "above_normal",
        },
      ],
      activePresetId: "p1",
    },
  ],
};

const mockScan: GameScanResult = {
  gameDir: "C:\\Games\\beatoraja",
  valid: true,
  coreJars: [
    {
      fileName: "lr2oraja-0.8.8-endlessdream-windows-pre0.4.1.jar",
      relPath: "lr2oraja-0.8.8-endlessdream-windows-pre0.4.1.jar",
      sizeBytes: 67847355,
      modifiedAt: "2026-08-27 23:16",
      variant: "endlessdream",
      displayName: "Endless Dream pre0.4.1",
      mainClass: "bms.player.beatoraja.MainLoader",
      builtinIrs: [
        { name: "LR2IR", homeUrl: "http://www.dream-pro.info/~lavalse/LR2IR/", className: "bms.player.beatoraja.ir.LR2IRAccessor" },
      ],
    },
    {
      fileName: "lr2oraja-0.8.8-endlessdream-windows-0.4.0.jar",
      relPath: "lr2oraja-0.8.8-endlessdream-windows-0.4.0.jar",
      sizeBytes: 65833446,
      modifiedAt: "2025-12-04 14:48",
      variant: "endlessdream",
      displayName: "Endless Dream 0.4.0",
      mainClass: "bms.player.beatoraja.MainLoader",
      builtinIrs: [],
    },
    {
      fileName: "beatoraja.jar",
      relPath: "beatoraja.jar",
      sizeBytes: 133326780,
      modifiedAt: "2024-09-30 23:04",
      variant: "beatoraja",
      displayName: "beatoraja (Stock)",
      mainClass: "bms.player.beatoraja.MainLoader",
      builtinIrs: [
        { name: "MochaIR", homeUrl: "https://mocha-repository.info/", className: "bms.player.beatoraja.ir.MochaIRConnection" },
      ],
    },
    {
      fileName: "lr2oraja.jar",
      relPath: "lr2oraja.jar",
      sizeBytes: 58391126,
      modifiedAt: "2026-02-23 23:00",
      variant: "lr2oraja",
      displayName: "LR2oraja",
      mainClass: "bms.player.beatoraja.MainLoader",
      builtinIrs: [],
    },
    {
      fileName: "lr2oraja-0.8.8-endlessdream-windows-pre0.3.2_ArenaEX.jar",
      relPath: "lr2oraja-0.8.8-endlessdream-windows-pre0.3.2_ArenaEX.jar",
      sizeBytes: 66078219,
      modifiedAt: "2026-01-18 17:47",
      variant: "arena",
      displayName: "Endless Dream pre0.3.2_ArenaEX",
      mainClass: "bms.player.beatoraja.MainLoader",
      builtinIrs: [],
    },
  ],
  discoveredMods: mockData.instances[0].mods,
  irPlugins: [
    {
      fileName: "bms_ir_ed_0.0.78.jar",
      relPath: "ir/bms_ir_ed_0.0.78.jar",
      sourceDir: "ir",
      isRenamedDisabled: false,
      irName: "BMS-IR",
      homeUrl: "https://bmsir.example.com/",
      className: "bms.player.beatoraja.ir.BmsIRConnection",
      sizeBytes: 145000,
    },
    {
      fileName: "minir-600.jar",
      relPath: "ir/minir-600.jar",
      sourceDir: "ir",
      isRenamedDisabled: false,
      irName: "MinIR",
      homeUrl: "https://www.gaftalk.com/minir/",
      className: "bms.player.beatoraja.ir.MinIRConnection",
      sizeBytes: 14200000,
    },
    {
      fileName: "dreampro-ir-plugin.jarr",
      relPath: "ir/dreampro-ir-plugin.jarr",
      sourceDir: "ir",
      isRenamedDisabled: true,
      irName: "DreamPro",
      homeUrl: "https://dreampro.example.com/",
      className: "bms.player.beatoraja.ir.DreamProIRConnection",
      sizeBytes: 98000,
    },
  ],
  players: [
    { id: "Player1", name: "Player1", configPath: "player/Player1/config_player.json", hasScoreDb: true, scoreDbSize: 6930432 },
    { id: "player2", name: "NO NAME", configPath: "player/player2/config_player.json", hasScoreDb: true, scoreDbSize: 0 },
  ],
  batFiles: [
    {
      fileName: "Lr2oraja-lumi.bat",
      coreJar: "lr2oraja-0.8.8-endlessdream-windows-pre0.4.1.jar",
      agentJars: ["lumi/lumi-agent.jar"],
      extraCp: ["lumi/byte-buddy.jar"],
      maxMemMb: 2048,
      companionCmd: "python C:\\Games\\beatoraja\\lumi\\lumi_driver.py",
      rawPreview: "",
    },
  ],
  runtimes: [
    {
      source: "bundled",
      javaExe: "C:\\RajaLauncher\\runtime\\bin\\java.exe",
      homeDir: "C:\\RajaLauncher\\runtime",
      version: "21.0.1",
      implementor: "BellSoft",
      hasJavafx: true,
      exists: true,
    },
    {
      source: "game_jre",
      javaExe: "C:\\Games\\beatoraja\\jre\\bin\\java.exe",
      homeDir: "C:\\Games\\beatoraja\\jre",
      version: "21.0.1",
      implementor: "BellSoft",
      hasJavafx: true,
      exists: true,
    },
  ],
  hasConfigSys: true,
  hasConfigBackup: true,
};

let mockSysPlayerName = "Player1";

export const api = {
  getSystemLocale: () =>
    isTauriEnv() ? invoke<string>("get_system_locale") : Promise.resolve(navigator.language || "en-US"),
  getLauncherData: () =>
    isTauriEnv() ? invoke<LauncherData>("get_launcher_data") : Promise.resolve(structuredClone(mockData)),
  saveLauncherData: (data: LauncherData) => {
    if (!isTauriEnv()) {
      mockData = structuredClone(data);
      return Promise.resolve(structuredClone(mockData));
    }
    return invoke<LauncherData>("save_launcher_data_cmd", { data });
  },
  addGameInstance: (gameDir: string, name?: string) =>
    invoke<LauncherData>("add_game_instance", { gameDir, name: name ?? null }),
  removeGameInstance: (instanceId: string) =>
    invoke<LauncherData>("remove_game_instance", { instanceId }),
  updateGameInstance: (instance: GameInstance) => {
    if (!isTauriEnv()) {
      mockData = {
        ...mockData,
        instances: mockData.instances.map((i) => (i.id === instance.id ? instance : i)),
      };
      return Promise.resolve(structuredClone(mockData));
    }
    return invoke<LauncherData>("update_game_instance", { instance });
  },
  scanInstance: (instanceId: string) =>
    isTauriEnv()
      ? invoke<GameScanResult>("scan_instance", { instanceId })
      : Promise.resolve(structuredClone(mockScan)),
  inspectCoreCapabilities: (
    gameDir: string,
    selectedCoreJar: string
  ): Promise<CoreJarCapabilities> =>
    isTauriEnv()
      ? invoke<CoreJarCapabilities>("inspect_core_capabilities_cmd", {
          gameDir,
          selectedCoreJar,
        })
      : Promise.resolve({ ...DEFAULT_FALLBACK_CORE_CAPABILITIES }),
  inspectModJar: (jarPath: string, gameDir: string) =>
    invoke<ModAgentConfig>("inspect_mod_jar", { jarPath, gameDir }),
  inspectJavaPath: (path: string) =>
    invoke<JavaRuntimeInfo>("inspect_java_path", { path }),
  probeInstanceZgcSupport: (
    gameDir: string,
    runtimeMode: string,
    customJavaPath: string | null,
    selectedCoreJar?: string | null
  ) =>
    isTauriEnv()
      ? invoke<ZgcProbeResult>("probe_instance_zgc_support", {
          gameDir,
          runtimeMode,
          customJavaPath,
          selectedCoreJar: selectedCoreJar ?? null,
        })
      : Promise.resolve({
          supported: true,
          javaExe: "runtime/bin/java.exe",
          version: "17",
          reason: null,
        }),
  readSysConfig: (gameDir: string): Promise<SysConfigPayload> =>
    isTauriEnv()
      ? invoke<SysConfigPayload>("read_sys_config_cmd", { gameDir })
      : Promise.resolve({
          hasEndlessDreamFields: true,
          raw: {
            playername: mockSysPlayerName,
            displaymode: "WINDOW",
            resolution: "FULLHD",
            useResolution: true,
            windowWidth: 1920,
            windowHeight: 1080,
            vsync: false,
            maxFramePerSecond: 0,
            bga: 0,
            bgaExpand: 1,
            folderlamp: true,
            bmsroot: ["C:\\BMS\\Songs", "C:\\Games\\beatoraja\\http_download"],
            tableURL: ["https://stellabms.xyz/sl/table.html", "https://stellabms.xyz/st/table.html", "https://darksabun.club/table/archive/insane1/"],
            audio: {
              driver: "PortAudio",
              driverName: "Headphones (USB Audio)",
              deviceBufferSize: 384,
              sampleRate: 48000,
              deviceSimultaneousSources: 128,
              systemvolume: 0.5,
              keyvolume: 0.5,
              bgvolume: 0.5,
              normalizeVolume: false,
            },
          },
        }),
  saveSysConfig: (gameDir: string, patch: Record<string, any>) =>
    invoke<SysConfigPayload>("save_sys_config_cmd", { gameDir, patch }),
  restoreSysConfigBak: (gameDir: string) =>
    invoke<number>("restore_sys_config_bak", { gameDir }),
  readPlayerConfig: (gameDir: string, playerId: string) =>
    isTauriEnv()
      ? invoke<PlayerConfigPayload>("read_player_config_cmd", { gameDir, playerId })
      : Promise.resolve({
          playerId,
          raw: {
            name: mockScan.players.find((p) => p.id === playerId)?.name ?? playerId,
            judgetiming: 0,
            lnmode: 0,
            gaugeAutoShift: 0,
            misslayerDuration: 500,
            exitPressDuration: 1000,
          },
          irAccounts: [
            { irname: "BMS-IR", userid: "Player1", password: "••••••••", irsend: 0, importscore: false, importrival: true },
          ],
          duplicateIrCount: 1,
        }),
  switchActivePlayer: (gameDir: string, playerId: string): Promise<SysConfigPayload> => {
    if (!isTauriEnv()) {
      const exists = mockScan.players.some((p) => p.id === playerId);
      if (!exists) {
        return Promise.reject(new Error(`Player profile '${playerId}' not found`));
      }
      mockSysPlayerName = playerId;
      return api.readSysConfig(gameDir);
    }
    return invoke<SysConfigPayload>("switch_active_player_cmd", { gameDir, playerId });
  },
  createPlayerProfile: (
    gameDir: string,
    playerId: string,
    displayName: string | null,
    activate: boolean
  ): Promise<PlayerProfileSummary[]> => {
    if (!isTauriEnv()) {
      const trimmedId = playerId.trim();
      if (!trimmedId || /[\\/:*?"<>|]/.test(trimmedId) || trimmedId === "." || trimmedId === "..") {
        return Promise.reject(new Error("Invalid player ID"));
      }
      if (mockScan.players.some((p) => p.id.toLowerCase() === trimmedId.toLowerCase())) {
        return Promise.reject(new Error(`Player '${trimmedId}' already exists`));
      }
      const resolvedName = displayName?.trim() || trimmedId;
      mockScan.players = [
        ...mockScan.players,
        {
          id: trimmedId,
          name: resolvedName,
          configPath: `player/${trimmedId}/config_player.json`,
          hasScoreDb: false,
          scoreDbSize: 0,
        },
      ];
      if (activate) {
        mockSysPlayerName = trimmedId;
      }
      return Promise.resolve(structuredClone(mockScan.players));
    }
    return invoke<PlayerProfileSummary[]>("create_player_profile_cmd", {
      gameDir,
      playerId,
      displayName,
      activate,
    });
  },
  renamePlayerDisplayName: (
    gameDir: string,
    playerId: string,
    displayName: string
  ): Promise<PlayerProfileSummary[]> => {
    if (!isTauriEnv()) {
      const trimmedName = displayName.trim();
      if (!trimmedName) {
        return Promise.reject(new Error("Display name cannot be empty"));
      }
      const exists = mockScan.players.some((p) => p.id === playerId);
      if (!exists) {
        return Promise.reject(new Error(`Player '${playerId}' not found`));
      }
      mockScan.players = mockScan.players.map((p) =>
        p.id === playerId ? { ...p, name: trimmedName } : p
      );
      return Promise.resolve(structuredClone(mockScan.players));
    }
    return invoke<PlayerProfileSummary[]>("rename_player_display_name_cmd", {
      gameDir,
      playerId,
      displayName,
    });
  },
  savePlayerConfig: (gameDir: string, playerId: string, patch: Record<string, any>) =>
    invoke<PlayerConfigPayload>("save_player_config_cmd", { gameDir, playerId, patch }),
  saveIrAccounts: (gameDir: string, playerId: string, accounts: IrAccountEntry[]) =>
    invoke<PlayerConfigPayload>("save_ir_accounts_cmd", {
      gameDir,
      playerId,
      accounts,
    }),
  listAudioDevices: () =>
    isTauriEnv()
      ? invoke<string[]>("list_audio_devices_cmd")
      : Promise.resolve(["Headphones (USB Audio)", "Speakers (Audio Device)"]),
  getCommandPreview: (instanceId: string, mode: string, bmsFile?: string) =>
    isTauriEnv()
      ? invoke<string>("get_command_preview", {
          instanceId,
          mode,
          bmsFile: bmsFile ?? null,
        })
      : Promise.resolve(
          `"C:\\RajaLauncher\\runtime\\bin\\java.exe" -javaagent:lumi/lumi-agent.jar -Xmx2048M -cp lr2oraja-0.8.8-endlessdream-windows-pre0.4.1.jar;ir/bms_ir_ed_0.0.78.jar;ir/minir-600.jar bms.player.beatoraja.MainLoader -s`
        ),
  launchGame: (instanceId: string, mode: string, bmsFile?: string) =>
    invoke<number>("launch_game_cmd", {
      req: { instanceId, mode, bmsFile: bmsFile ?? null },
    }),
  stopGame: () => invoke<void>("stop_game_cmd"),
  getGameState: () =>
    isTauriEnv()
      ? invoke<GameStateEvent>("get_game_state")
      : Promise.resolve({ running: false, pid: null, coreJar: null, mode: null, message: null }),
  testIrLogin: (params: {
    instanceId: string;
    irJarRel: string | null;
    irName: string;
    irClass: string | null;
    userid: string;
    password: string;
    playerName: string;
  }) => invoke<IrLoginTestResult>("test_ir_login_cmd", params),
  backupScoreDb: (gameDir: string, playerId: string) =>
    invoke<ToolboxActionResult>("backup_score_db_cmd", { gameDir, playerId }),
  cleanLockFiles: (gameDir: string) =>
    invoke<ToolboxActionResult>("clean_lock_files_cmd", { gameDir }),
  listLogFiles: (gameDir: string) =>
    isTauriEnv()
      ? invoke<string[]>("list_log_files_cmd", { gameDir })
      : Promise.resolve(["beatoraja_log.xml", "endlessdream.log", "lumi-agent.log"]),
  readGameLogFile: (gameDir: string, fileName: string) =>
    isTauriEnv()
      ? invoke<string>("read_game_log_file_cmd", { gameDir, fileName })
      : Promise.resolve("[INFO] Sample log content..."),
  pathExists: (path: string) =>
    isTauriEnv() ? invoke<boolean>("path_exists", { path }) : Promise.resolve(true),

  // Difficulty tables
  inspectTables: (gameDir: string, tableUrls: string[], tableDir?: string) =>
    isTauriEnv()
      ? invoke<TableEntryInfo[]>("inspect_tables_cmd", {
          gameDir,
          tableDir: tableDir ?? null,
          tableUrls,
        })
      : Promise.resolve<TableEntryInfo[]>(
          tableUrls.map((url, idx) => ({
            url,
            loaded: idx < 2,
            name:
              idx === 0
                ? "Satellite"
                : idx === 1
                ? "Stella"
                : "第1発狂BMS難易度表",
            symbol: idx === 0 ? "sl" : idx === 1 ? "st" : "★",
            folderCount: idx === 0 ? 13 : 13,
            songCount: idx === 0 ? 1420 : idx === 1 ? 1185 : 0,
            courseCount: idx === 0 ? 12 : 8,
            bmtFile: idx < 2 ? "demo.bmt" : null,
            fileSize: idx < 2 ? 124000 : 0,
            updatedAt: idx < 2 ? "2026-09-04 09:36" : null,
          }))
        ),
  checkTableUpdates: (gameDir: string, urls: string[], tableDir?: string) =>
    isTauriEnv()
      ? invoke<TableUpdateCheckResult[]>("check_table_updates_cmd", {
          gameDir,
          tableDir: tableDir ?? null,
          urls,
        })
      : Promise.resolve<TableUpdateCheckResult[]>(
          urls.map((url, i) => ({
            url,
            status: i === 0 ? "update_available" : i === 1 ? "up_to_date" : "not_loaded",
            remoteName: i === 0 ? "Satellite" : i === 1 ? "Stella" : "★第1発狂BMS難易度表",
            remoteSymbol: i === 0 ? "sl" : i === 1 ? "st" : "★",
            remoteSongCount: i === 0 ? 1438 : i === 1 ? 1185 : 850,
            localSongCount: i === 0 ? 1420 : i === 1 ? 1185 : 0,
            delta: i === 0 ? 18 : i === 1 ? 0 : 850,
            message: null,
          }))
        ),
  updateTables: (
    instanceId: string,
    urls: string[],
    newOnly = false,
    tableDir?: string
  ) =>
    invoke<TableUpdateBatchResult>("update_tables_cmd", {
      instanceId,
      tableDir: tableDir ?? null,
      urls,
      newOnly,
    }),

  // Everything & Turbo SongDB
  getEverythingStatus: () =>
    isTauriEnv()
      ? invoke<EverythingStatus>("get_everything_status_cmd")
      : Promise.resolve<EverythingStatus>({
          mode: "bundled_running",
          instanceName: "Bundled Everything (RajaLauncher)",
          bundledAvailable: true,
          bundledExePath: "C:\\RajaLauncher\\runtime\\everything\\Everything.exe",
          esCliAvailable: false,
          pipeDetected: true,
          detail: "Connected via Bundled Headless Everything (RajaLauncher)",
        }),
  startBundledEverything: (bmsRoots: string[]) =>
    invoke<EverythingStatus>("start_bundled_everything_cmd", { bmsRoots }),
  stopBundledEverything: () =>
    invoke<EverythingStatus>("stop_bundled_everything_cmd"),
  getSongdbStats: (gameDir: string, bmsRoots: string[]) =>
    isTauriEnv()
      ? invoke<SongDbStats>("get_songdb_stats_cmd", { gameDir, bmsRoots })
      : Promise.resolve<SongDbStats>({
          exists: true,
          dbPath: `${gameDir}\\songdata.db`,
          dbSizeBytes: 72228864,
          updatedAt: "2026-09-07 12:56",
          totalSongs: 143403,
          totalFolders: 12838,
          rootStats: bmsRoots.map((p, i) => ({
            path: p,
            exists: true,
            songCount: i === 0 ? 128410 : i === 1 ? 9840 : 5153,
          })),
        }),
  scanSongLibrary: (
    instanceId: string,
    bmsRoots: string[],
    mode: "turbo" | "full",
    targetRoot?: string
  ) =>
    invoke<SongScanSummary>("scan_song_library_cmd", {
      instanceId,
      bmsRoots,
      targetRoot: targetRoot ?? null,
      mode,
    }),
  importSongPack: (
    instanceId: string,
    bmsRoots: string[],
    zipPath: string,
    targetRoot: string
  ) =>
    invoke<SongScanSummary>("import_song_pack_cmd", {
      instanceId,
      bmsRoots,
      zipPath,
      targetRoot,
    }),

  // Skins & Live Part Preview
  scanAllSkins: (instanceId: string, skinDir?: string) =>
    invoke<SkinListItem[]>("scan_all_skins_cmd", {
      instanceId,
      skinDir: skinDir ?? null,
    }),
  inspectSkinDetail: (
    instanceId: string,
    skinRelPath: string,
    properties?: SkinPropertyValues | null
  ) =>
    invoke<SkinDetailPayload>("inspect_skin_detail_cmd", {
      instanceId,
      skinRelPath,
      properties: properties ?? null,
    }),
  readSkinAsset: (gameDir: string, assetPath: string) =>
    invoke<string>("read_skin_asset_cmd", { gameDir, assetPath }),
  resolveSkinSourceOverride: (
    gameDir: string,
    skinRelPath: string,
    sourcePattern: string,
    customFilePattern: string,
    selectedFileName: string
  ) =>
    invoke<string | null>("resolve_skin_source_override_cmd", {
      gameDir,
      skinRelPath,
      sourcePattern,
      customFilePattern,
      selectedFileName,
    }),
  readPlayerSkins: (gameDir: string, playerId: string) =>
    invoke<SkinSlotConfig[]>("read_player_skins_cmd", { gameDir, playerId }),
  savePlayerSkinSlot: (
    gameDir: string,
    playerId: string,
    slotConfig: SkinSlotConfig
  ) =>
    invoke<SkinSlotConfig[]>("save_player_skin_slot_cmd", {
      gameDir,
      playerId,
      slotConfig,
    }),
  lookupSkinHistory: (gameDir: string, playerId: string, skinPath: string) =>
    invoke<SkinPropertyValues | null>("lookup_skin_history_cmd", {
      gameDir,
      playerId,
      skinPath,
    }),

  // Generic Plugin UI Host
  listPluginUis: (instanceId: string): Promise<PluginUiDescriptor[]> =>
    isTauriEnv()
      ? invoke<PluginUiDescriptor[]>("list_plugin_uis", { instanceId })
      : Promise.resolve([]),
  pluginGetContext: (
    instanceId: string,
    modId: string
  ): Promise<PluginContextPayload> =>
    invoke<PluginContextPayload>("plugin_get_context", { instanceId, modId }),
  pluginReadDataFile: (
    instanceId: string,
    modId: string,
    relPath: string
  ): Promise<string | null> =>
    invoke<string | null>("plugin_read_data_file", {
      instanceId,
      modId,
      relPath,
    }),
  pluginWriteDataFile: (
    instanceId: string,
    modId: string,
    relPath: string,
    content: string
  ): Promise<void> =>
    invoke<void>("plugin_write_data_file", {
      instanceId,
      modId,
      relPath,
      content,
    }),
  pluginListLocalTables: (
    instanceId: string,
    modId: string
  ): Promise<LocalTableInfo[]> =>
    invoke<LocalTableInfo[]>("plugin_list_local_tables", { instanceId, modId }),
  pluginHttpRequest: (
    instanceId: string,
    modId: string,
    req: PluginHttpRequest
  ): Promise<PluginHttpResponse> =>
    invoke<PluginHttpResponse>("plugin_http_request", {
      instanceId,
      modId,
      req,
    }),
  pluginSetModEnabled: (
    instanceId: string,
    modId: string,
    enabled: boolean
  ): Promise<LauncherData> =>
    invoke<LauncherData>("plugin_set_mod_enabled", {
      instanceId,
      modId,
      enabled,
    }),

  // Online Installer, Incremental Updater & Launcher Self-Updater
  getLauncherVersion: (): Promise<string> =>
    isTauriEnv()
      ? invoke<string>("get_launcher_version_cmd")
      : Promise.resolve("0.1.0"),
  getEnhancedInstallState: (
    gameDir: string
  ): Promise<InstalledEnhancedState | null> =>
    isTauriEnv()
      ? invoke<InstalledEnhancedState | null>("get_enhanced_install_state_cmd", {
          gameDir,
        })
      : Promise.resolve(null),
  checkEnhancedUpdate: (
    gameDir: string | null,
    includePrerelease: boolean,
    forceRefresh = false
  ): Promise<EnhancedUpdateCheckResult> =>
    invoke<EnhancedUpdateCheckResult>("check_enhanced_update_cmd", {
      gameDir,
      includePrerelease,
      forceRefresh,
    }),
  planEnhancedUpdate: (
    gameDir: string,
    manifest: EnhancedManifest
  ): Promise<EnhancedUpdatePlan> =>
    invoke<EnhancedUpdatePlan>("plan_enhanced_update_cmd", {
      gameDir,
      manifest,
    }),
  applyEnhancedUpdate: (params: {
    gameDir: string;
    manifest: EnhancedManifest;
    assetUrls: EnhancedAssetUrls;
    allowInPlaceAdopt: boolean;
    allowModifiedOverwrite: boolean;
    mirrorBaseUrl: string | null;
    customInstanceName: string | null;
    targetInstanceId?: string | null;
    bindEnhancedCore?: boolean;
  }): Promise<EnhancedApplyResult> =>
    invoke<EnhancedApplyResult>("apply_enhanced_update_cmd", params),
  setInstanceUpdateChannel: (
    instanceId: string,
    channel: InstanceUpdateChannel
  ): Promise<LauncherData> =>
    invoke<LauncherData>("set_instance_update_channel_cmd", {
      instanceId,
      channel,
    }),
  saveUpdateMirrorUrl: (mirrorBaseUrl: string | null): Promise<string | null> =>
    isTauriEnv()
      ? invoke<string | null>("save_update_mirror_url_cmd", { mirrorBaseUrl })
      : Promise.resolve(mirrorBaseUrl?.trim() || null),
  inspectOfflineEnhancedBundle: (
    bundleDir: string,
    gameDir: string
  ): Promise<OfflineEnhancedInspectResult> =>
    invoke<OfflineEnhancedInspectResult>("inspect_offline_enhanced_bundle_cmd", {
      bundleDir,
      gameDir,
    }),
  applyOfflineEnhancedBundle: (params: {
    bundleDir: string;
    gameDir: string;
    allowInPlaceAdopt: boolean;
    allowModifiedOverwrite: boolean;
    customInstanceName: string | null;
    targetInstanceId?: string | null;
    bindEnhancedCore?: boolean;
  }): Promise<EnhancedApplyResult> =>
    invoke<EnhancedApplyResult>("apply_offline_enhanced_bundle_cmd", params),
  cancelUpdater: (): Promise<void> =>
    isTauriEnv() ? invoke<void>("cancel_updater_cmd") : Promise.resolve(),
  rollbackEnhancedUpdate: (gameDir: string): Promise<RollbackResult> =>
    invoke<RollbackResult>("rollback_enhanced_update_cmd", { gameDir }),
  recoverEnhancedTransaction: (gameDir: string): Promise<boolean> =>
    isTauriEnv()
      ? invoke<boolean>("recover_enhanced_transaction_cmd", { gameDir })
      : Promise.resolve(false),
  checkLauncherUpdate: (
    includePrerelease: boolean,
    forceRefresh = false
  ): Promise<LauncherUpdateCheckResult> =>
    invoke<LauncherUpdateCheckResult>("check_launcher_update_cmd", {
      includePrerelease,
      forceRefresh,
    }),
  applyLauncherSelfUpdate: (params: {
    manifest: LauncherManifest;
    assetUrl: string;
    mirrorBaseUrl: string | null;
  }): Promise<LauncherSelfUpdateResult> =>
    invoke<LauncherSelfUpdateResult>("apply_launcher_self_update_cmd", params),
  checkBundledRuntimeStatus: (
    gameDir: string | null,
    selectedCoreJar: string | null,
    includePrerelease: boolean,
    forceRefresh = false
  ): Promise<BundledRuntimeStatusResult> => {
    if (!isTauriEnv()) {
      const bundledRt = mockScan.runtimes.find((r) => r.source === "bundled");
      const trimmedDir = (gameDir ?? "C:\\RajaLauncher").replace(/[\\/]+$/, "");
      const installTargetDir = `${trimmedDir}\\runtime`;
      return Promise.resolve({
        bundledExists: Boolean(bundledRt?.exists),
        bundledHomeDir: bundledRt?.homeDir || installTargetDir,
        installTargetDir,
        updateAvailable: false,
        installedRuntimeVersion: bundledRt?.exists ? bundledRt.version : null,
        latestTag: "enhanced-preview",
        latestBuildId: 1,
        latestRuntimeVersion: "17.0.14",
        runtimeAssetName: "beatoraja-enhanced-runtime-win-x64.zip",
        runtimeSizeBytes: 68 * 1024 * 1024,
        runtimeAssetUrl: "https://github.com/brkDOTstl/beatoraja/releases/latest",
        manifest: {
          schemaVersion: 1,
          channel: "enhanced",
          repo: "brkDOTstl/beatoraja",
          platform: "windows-x64",
          tag: "enhanced-preview",
          buildId: 1,
          gameVersion: "0.9.0",
          commitSha: "0000000",
          publishedAt: "2026-01-01T00:00:00Z",
          minLauncherVersion: "0.1.0",
          components: {
            core: {
              version: "0.9.0",
              asset: "core.zip",
              size: 0,
              sha256: "",
              managedFiles: [],
              seedFiles: [],
              preservePaths: [],
              ensureDirs: [],
            },
            deps: {
              version: "0.9.0",
              asset: "deps.zip",
              size: 0,
              sha256: "",
              managedFiles: [],
              seedFiles: [],
              preservePaths: [],
              ensureDirs: [],
            },
            runtime: {
              version: "17.0.14",
              asset: "beatoraja-enhanced-runtime-win-x64.zip",
              size: 68 * 1024 * 1024,
              sha256: "",
              managedFiles: [],
              seedFiles: [],
              preservePaths: [],
              ensureDirs: [],
            },
          },
          protectedPaths: [],
          ensureDirs: [],
        },
        expectedJavaMajor: 17,
        targetCorePlayJavaMajor: null,
        targetCoreConfigJavaMajor: null,
        targetCoreRequiresJavafxWeb: false,
        targetCoreCompatibilityWarning: null,
      });
    }
    return invoke<BundledRuntimeStatusResult>("check_bundled_runtime_status_cmd", {
      gameDir: gameDir ?? null,
      selectedCoreJar: selectedCoreJar ?? null,
      includePrerelease,
      forceRefresh,
    });
  },
  installBundledRuntime: (params: {
    gameDir: string | null;
    selectedCoreJar: string | null;
    manifest: EnhancedManifest;
    runtimeAssetUrl: string;
    mirrorBaseUrl: string | null;
    allowUpdateExisting: boolean;
  }): Promise<StandaloneRuntimeInstallResult> => {
    if (!isTauriEnv()) {
      return Promise.reject(
        new Error("Bundled runtime installation is only available in the desktop app.")
      );
    }
    return invoke<StandaloneRuntimeInstallResult>("install_bundled_runtime_cmd", {
      gameDir: params.gameDir ?? null,
      selectedCoreJar: params.selectedCoreJar ?? null,
      manifest: params.manifest,
      runtimeAssetUrl: params.runtimeAssetUrl,
      mirrorBaseUrl: params.mirrorBaseUrl ?? null,
      allowUpdateExisting: params.allowUpdateExisting,
    });
  },
  listModFeeds: (): Promise<ModFeedSource[]> => {
    if (!isTauriEnv()) {
      return Promise.resolve([
        {
          id: "official.beatoraja-mods",
          name: "Beatoraja Official MODs",
          url: "https://raw.githubusercontent.com/brkDOTstl/Beatoraja-Mods/main/mods-index.json",
          enabled: true,
          trust: "official",
        },
      ]);
    }
    return invoke<ModFeedSource[]>("list_mod_feeds_cmd");
  },
  addModFeed: (url: string, name?: string): Promise<ModFeedSource[]> =>
    invoke<ModFeedSource[]>("add_mod_feed_cmd", { url, name: name || null }),
  removeModFeed: (feedId: string): Promise<ModFeedSource[]> =>
    invoke<ModFeedSource[]>("remove_mod_feed_cmd", { feedId }),
  toggleModFeed: (feedId: string, enabled: boolean): Promise<ModFeedSource[]> =>
    invoke<ModFeedSource[]>("toggle_mod_feed_cmd", { feedId, enabled }),
  checkModUpdates: (instanceId: string): Promise<ModFeedsCheckResult> =>
    invoke<ModFeedsCheckResult>("check_mod_updates_cmd", { instanceId }),
  installModFromFeed: (
    instanceId: string,
    feedId: string,
    modId: string
  ): Promise<ModInstallResult> =>
    invoke<ModInstallResult>("install_mod_from_feed_cmd", {
      instanceId,
      feedId,
      modId,
    }),
  setSpiModEnabled: (
    instanceId: string,
    modId: string,
    enabled: boolean
  ): Promise<GameInstance> =>
    invoke<GameInstance>("set_spi_mod_enabled_cmd", {
      instanceId,
      modId,
      enabled,
    }),
};
