export type Language = "zh" | "ja" | "en";

export interface LauncherData {
  language: Language | null;
  activeInstanceId: string | null;
  instances: GameInstance[];
  globalCustomJavaPath: string | null;
}

export interface GameInstance {
  id: string;
  name: string;
  gameDir: string;
  selectedCoreJar: string | null;
  runtimeMode: "bundled" | "game_jre" | "custom" | "system";
  customJavaPath: string | null;
  jvmMaxMemMb: number;
  jvmExtraArgs: string;
  processPriority: "normal" | "above_normal" | "high";
  protectConfig: boolean;
  mods: ModAgentConfig[];
  enabledIrPaths: string[];
  extraIrDirs: string[];
  presets: LaunchPreset[];
  activePresetId: string | null;
}

export interface ModAgentConfig {
  id: string;
  name: string;
  jarPath: string;
  enabled: boolean;
  agentArgs: string;
  extraClasspath: string[];
  extraJvmArgs: string[];
  preLaunchCmd: string;
  killCompanionOnExit: boolean;
  premainClass: string | null;
  version: string | null;
  description: string;
  autoDiscovered: boolean;
}

export interface LaunchPreset {
  id: string;
  name: string;
  coreJar: string;
  enabledModIds: string[];
  enabledIrPaths: string[];
  jvmMaxMemMb: number;
  jvmExtraArgs: string;
  processPriority: "normal" | "above_normal" | "high";
}

export interface BuiltinIrInfo {
  name: string;
  homeUrl: string;
  className: string;
}

export interface CoreJarInfo {
  fileName: string;
  relPath: string;
  sizeBytes: number;
  modifiedAt: string;
  variant: "beatoraja" | "lr2oraja" | "endlessdream" | "arena" | "custom";
  displayName: string;
  mainClass: string | null;
  builtinIrs: BuiltinIrInfo[];
}

export interface IrPluginInfo {
  fileName: string;
  relPath: string;
  sourceDir: string;
  isRenamedDisabled: boolean;
  irName: string;
  homeUrl: string;
  className: string;
  sizeBytes: number;
}

export interface IrAccountEntry {
  irname: string;
  userid: string;
  password: string;
  irsend: number;
  importscore: boolean;
  importrival: boolean;
}

export interface JavaRuntimeInfo {
  source: "bundled" | "game_jre" | "custom" | "system";
  javaExe: string;
  homeDir: string;
  version: string;
  implementor: string;
  hasJavafx: boolean;
  exists: boolean;
}

export interface PlayerProfileSummary {
  id: string;
  name: string;
  configPath: string;
  hasScoreDb: boolean;
  scoreDbSize: number;
}

export interface BatImportSuggestion {
  fileName: string;
  coreJar: string | null;
  agentJars: string[];
  extraCp: string[];
  maxMemMb: number | null;
  companionCmd: string | null;
  rawPreview: string;
}

export interface GameScanResult {
  gameDir: string;
  valid: boolean;
  coreJars: CoreJarInfo[];
  discoveredMods: ModAgentConfig[];
  irPlugins: IrPluginInfo[];
  players: PlayerProfileSummary[];
  batFiles: BatImportSuggestion[];
  runtimes: JavaRuntimeInfo[];
  hasConfigSys: boolean;
  hasConfigBackup: boolean;
}

export interface SysConfigPayload {
  raw: Record<string, any>;
  hasEndlessDreamFields: boolean;
}

export interface PlayerConfigPayload {
  playerId: string;
  raw: Record<string, any>;
  irAccounts: IrAccountEntry[];
  duplicateIrCount: number;
}

export interface GameStateEvent {
  running: boolean;
  pid: number | null;
  coreJar: string | null;
  mode: string | null;
  message: string | null;
}

export interface LogLineEvent {
  timestamp: string;
  level: "info" | "stdout" | "stderr" | "warn" | "error";
  text: string;
}

export interface IrLoginTestResult {
  success: boolean;
  message: string;
  playerName: string | null;
  irName: string;
}

export interface ToolboxActionResult {
  success: boolean;
  message: string;
  detail: string | null;
}

export interface TableEntryInfo {
  url: string;
  loaded: boolean;
  name: string;
  symbol: string;
  folderCount: number;
  songCount: number;
  courseCount: number;
  bmtFile: string | null;
  fileSize: number;
  updatedAt: string | null;
}

export interface TableUpdateCheckResult {
  url: string;
  status: "up_to_date" | "update_available" | "not_loaded" | "error";
  remoteName: string | null;
  remoteSymbol: string | null;
  remoteSongCount: number | null;
  localSongCount: number;
  delta: number;
  message: string | null;
}

export interface TableUpdateProgressEvent {
  running: boolean;
  current: number;
  total: number;
  currentUrl: string | null;
  message: string;
}

export interface TableUpdateItemResult {
  url: string;
  status: "updated" | "skipped" | "error";
  name: string | null;
  symbol: string | null;
  folderCount: number;
  songCount: number;
  courseCount: number;
  message: string | null;
}

export interface TableUpdateBatchResult {
  updated: number;
  skipped: number;
  failed: number;
  results: TableUpdateItemResult[];
}

export interface EverythingStatus {
  mode: "system" | "bundled_running" | "bundled_stopped" | "es_cli" | "unavailable";
  instanceName: string | null;
  bundledAvailable: boolean;
  bundledExePath: string;
  esCliAvailable: boolean;
  pipeDetected: boolean;
  detail: string;
}

export interface RootSongStat {
  path: string;
  exists: boolean;
  songCount: number;
}

export interface SongDbStats {
  exists: boolean;
  dbPath: string;
  dbSizeBytes: number;
  updatedAt: string | null;
  totalSongs: number;
  totalFolders: number;
  rootStats: RootSongStat[];
}

export interface SongScanProgressEvent {
  running: boolean;
  phase: "discover" | "diff" | "prune" | "update" | "done" | "error";
  engine: "everything" | "parallel_fs" | "native_full" | "pack_import";
  discoveredFiles: number;
  changedFolders: number;
  processedFolders: number;
  removedSongs: number;
  elapsedMs: number;
  message: string;
}

export interface SongScanSummary {
  engine: string;
  discoveredFiles: number;
  changedFolders: number;
  removedSongs: number;
  elapsedMs: number;
  message: string;
}

export interface SkinListItem {
  path: string;
  name: string;
  author: string;
  skinTypeId: number;
  skinTypeName: string;
  resolutionW: number;
  resolutionH: number;
  format: "lua" | "json" | "lr2";
}

export interface SkinCustomOptionDef {
  name: string;
  contents: string[];
  optionIds: number[];
  defaultOption: number;
}

export interface SkinFileChoice {
  fileName: string;
  absPath: string;
  isDir: boolean;
}

export interface SkinCustomFileDef {
  name: string;
  pattern: string;
  defaultName: string;
  choices: SkinFileChoice[];
}

export interface SkinCustomOffsetDef {
  name: string;
  id: number;
  x: boolean;
  y: boolean;
  w: boolean;
  h: boolean;
  r: boolean;
  a: boolean;
}

export interface SkinCategoryDef {
  name: string;
  items: string[];
}

export interface SkinSourceDef {
  id: string;
  pattern: string;
  resolvedPath: string;
}

export interface SkinSpriteDef {
  id: string;
  srcId: string;
  kind: "image" | "slider" | "hidden" | "lift" | "value";
  x: number;
  y: number;
  w: number;
  h: number;
  divx: number;
  divy: number;
  cycle: number;
  timerId: number;
  digit?: number;
  align?: number;
  space?: number;
}

export interface SkinKeyframeDef {
  time: number;
  x: number;
  y: number;
  w: number;
  h: number;
  a: number;
  r: number;
  g: number;
  b: number;
  angle: number;
  acc: number;
}

export interface SkinDestDef {
  id: string;
  blend: number;
  loopTime: number;
  timerId: number;
  offsetIds: number[];
  keyframes: SkinKeyframeDef[];
}

export interface SkinLaneDef {
  index: number;
  x: number;
  y: number;
  w: number;
  h: number;
  noteH?: number;
  noteId: string;
  lnStartId: string;
  lnBodyId: string;
  lnEndId: string;
  mineId: string;
}

export interface SkinJudgeDef {
  index: number;
  shift: boolean;
  images: SkinDestDef[];
  numbers: SkinDestDef[];
}

export interface SkinDetailPayload {
  header: SkinListItem;
  options: SkinCustomOptionDef[];
  files: SkinCustomFileDef[];
  offsets: SkinCustomOffsetDef[];
  categories: SkinCategoryDef[];
  canvasW: number;
  canvasH: number;
  sources: SkinSourceDef[];
  sprites: SkinSpriteDef[];
  destinations: SkinDestDef[];
  lanes: SkinLaneDef[];
  noteOffsetIds: number[];
  judges: SkinJudgeDef[];
}

export interface SkinOptionValue {
  name: string;
  value: number;
}

export interface SkinFileValue {
  name: string;
  path: string;
}

export interface SkinOffsetValue {
  name: string;
  x: number;
  y: number;
  w: number;
  h: number;
  r: number;
  a: number;
}

export interface SkinPropertyValues {
  option: SkinOptionValue[];
  file: SkinFileValue[];
  offset: SkinOffsetValue[];
}

export interface SkinSlotConfig {
  slotIndex: number;
  path: string;
  properties: SkinPropertyValues;
}

export interface SongReqTableFolder {
  name: string;
  order: number;
  songCount: number;
}

export interface SongReqTableInfo {
  key: string;
  tag: string;
  name: string;
  url: string;
  folders: SongReqTableFolder[];
}

export interface SongReqTableRangeConfig {
  enabled: boolean;
  minOrder: number;
  maxOrder: number;
}

export interface SongReqConfig {
  enabled: boolean;
  roomOpen?: boolean;
  roomName?: string;
  folderName?: string;
  language?: "auto" | "ja" | "en" | "zh";
  allowOutsideTables?: boolean;
  port: number;
  workerPublicUrl: string;
  workerWsUrl: string;
  lanPin: string;
  inGameMenuKey?: string;
  maxQueueSize: number;
  maxPerUser: number;
  cooldownSec: number;
  allowDuplicates: boolean;
  duplicateCooldownMin: number;
  minLevel: number;
  maxLevel: number;
  notesMin: number;
  notesMax: number;
  bpmMax: number;
  lengthMaxSec: number;
  lnPolicy: "allow" | "ban" | "only";
  minePolicy: "allow" | "ban";
  soflanPolicy: "allow" | "ban";
  keyModes: number[];
  defaultOverlayStyle: "v1" | "v2" | "v3";
  obsOverlayMode: "all" | "queue" | "qr";
  obsResolution?: "compact" | "720p" | "1080p";
  obsQrSize?: number;
  obsScale?: number;
  obsOpacity?: number;
  obsMaxQueueItems?: number;
  obsShowTimer?: boolean;
  obsShowLastResult?: boolean;
  sessionRequestLimit?: number;
  autoRemoveOnFinish: boolean;
  removeOnlyOnClear: boolean;
  clearReqText: string;
  tableRanges: Record<string, SongReqTableRangeConfig>;
  songBlacklist?: string[];
}

export interface SongReqQueueItem {
  id: string;
  sha256: string;
  md5: string;
  title: string;
  artist: string;
  tableTag: string;
  tableLevel: string;
  bpm: number;
  notes: number;
  lengthSec: number;
  requesterName: string;
  fingerprintHash?: string;
  ipHash?: string;
  createdAt: number;
  pinned: boolean;
  prevClear: number;
  prevBp: number;
}

export interface SongReqFinishedResult {
  id: string;
  sha256: string;
  title: string;
  artist: string;
  tableTag: string;
  tableLevel: string;
  requesterName: string;
  clear: number;
  prevClear: number;
  minbp: number;
  prevBp: number;
  exscore: number;
  notes: number;
  finishedAt: number;
  passed: boolean;
}

export interface SongReqBlacklistEntry {
  fingerprintHash: string;
  ipHash: string;
  nickname: string;
  reason: string;
  bannedAt: number;
}

export interface SongReqOverview {
  agentInstalled: boolean;
  agentEnabled: boolean;
  running: boolean;
  port: number;
  lanIp: string;
  lanAdminUrl: string;
  obsOverlayUrl: string;
  roomSlug: string;
  publicViewerUrl: string;
  workerConnected: boolean;
  workerStatusText: string;
  totalSongs: number;
  config: SongReqConfig;
  queue: SongReqQueueItem[];
  blacklist: SongReqBlacklistEntry[];
  history: SongReqFinishedResult[];
  lastResult: SongReqFinishedResult | null;
  tables: SongReqTableInfo[];
}
