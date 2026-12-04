import { invoke } from "@tauri-apps/api/core";
import type {
  EverythingStatus,
  GameInstance,
  GameScanResult,
  GameStateEvent,
  IrAccountEntry,
  IrLoginTestResult,
  JavaRuntimeInfo,
  LauncherData,
  ModAgentConfig,
  PlayerConfigPayload,
  SkinDetailPayload,
  SkinListItem,
  SkinPropertyValues,
  SkinSlotConfig,
  SongDbStats,
  SongReqConfig,
  SongReqOverview,
  SongScanSummary,
  SysConfigPayload,
  TableEntryInfo,
  TableUpdateBatchResult,
  TableUpdateCheckResult,
  ToolboxActionResult,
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
  inspectModJar: (jarPath: string, gameDir: string) =>
    invoke<ModAgentConfig>("inspect_mod_jar", { jarPath, gameDir }),
  inspectJavaPath: (path: string) =>
    invoke<JavaRuntimeInfo>("inspect_java_path", { path }),
  readSysConfig: (gameDir: string): Promise<SysConfigPayload> =>
    isTauriEnv()
      ? invoke<SysConfigPayload>("read_sys_config_cmd", { gameDir })
      : Promise.resolve({
          hasEndlessDreamFields: true,
          raw: {
            playername: "Player1",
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
          raw: { name: "Player1", judgetiming: 0, lnmode: 0, gaugeAutoShift: 0, misslayerDuration: 500, exitPressDuration: 1000 },
          irAccounts: [
            { irname: "BMS-IR", userid: "Player1", password: "••••••••", irsend: 0, importscore: false, importrival: true },
          ],
          duplicateIrCount: 1,
        }),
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

  // Remote Song Request
  getSongReqOverview: (instanceId: string): Promise<SongReqOverview> =>
    isTauriEnv()
      ? invoke<SongReqOverview>("get_songreq_overview_cmd", { instanceId })
      : Promise.resolve({
          agentInstalled: true,
          agentEnabled: true,
          running: false,
          port: 2626,
          lanIp: "192.168.1.50",
          lanAdminUrl: "http://192.168.1.50:2626/admin",
          obsOverlayUrl: "http://127.0.0.1:2626/overlay",
          roomSlug: "",
          publicViewerUrl: "",
          workerConnected: false,
          workerStatusText: "waiting_for_game",
          totalSongs: 141092,
          config: {
            enabled: true,
            language: "auto" as const,
            inGameMenuKey: "HOME",
            port: 2626,
            workerPublicUrl: "https://req.otogame-lab.com",
            workerWsUrl: "wss://req.otogame-lab.com",
            lanPin: "4821",
            maxQueueSize: 20,
            maxPerUser: 3,
            cooldownSec: 90,
            allowDuplicates: false,
            duplicateCooldownMin: 15,
            minLevel: 0,
            maxLevel: 99,
            notesMin: 0,
            notesMax: 99999,
            bpmMax: 999,
            lengthMaxSec: 600,
            lnPolicy: "allow" as const,
            minePolicy: "allow" as const,
            soflanPolicy: "allow" as const,
            keyModes: [7],
            defaultOverlayStyle: "v1" as const,
            obsOverlayMode: "all" as const,
            obsResolution: "720p" as const,
            obsQrSize: 180,
            autoRemoveOnFinish: true,
            removeOnlyOnClear: false,
            clearReqText: "EASY",
            tableRanges: {},
          },
          queue: [],
          blacklist: [],
          history: [],
          lastResult: null,
          tables: [],
        }),
  saveSongReqConfig: (instanceId: string, config: SongReqConfig): Promise<SongReqOverview> =>
    isTauriEnv()
      ? invoke<SongReqOverview>("save_songreq_config_cmd", { instanceId, config })
      : api.getSongReqOverview(instanceId).then((o) => ({ ...o, config })),
  toggleSongReqMod: (instanceId: string, enabled: boolean): Promise<[LauncherData, SongReqOverview]> =>
    isTauriEnv()
      ? invoke<[LauncherData, SongReqOverview]>("toggle_songreq_mod_cmd", {
          instanceId,
          enabled,
        })
      : api.getSongReqOverview(instanceId).then(
          (o): [LauncherData, SongReqOverview] => [mockData, { ...o, agentEnabled: enabled }]
        ),
  songReqAction: (
    instanceId: string,
    action: "pin" | "remove" | "clear" | "ban" | "unban" | "rotate",
    payload: Record<string, unknown> = {}
  ) =>
    isTauriEnv()
      ? invoke<Record<string, unknown>>("songreq_action_cmd", {
          instanceId,
          action,
          payload,
        })
      : Promise.resolve({ ok: true }),
};
