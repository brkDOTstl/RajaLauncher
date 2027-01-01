export type Language = "zh" | "ja" | "en";

export type WasapiMode = "off" | "shared-lowlatency" | "exclusive";

export function normalizeWasapiMode(mode?: WasapiMode): WasapiMode {
  return mode === "shared-lowlatency" || mode === "exclusive" ? mode : "off";
}

export type GcPreset = "default" | "auto-zgc" | "zgc" | "g1-lowpause";

export type InstanceUpdateChannel =
  | "auto"
  | "enhanced"
  | "enhanced_dev"
  | "unmanaged";

export function normalizeInstanceUpdateChannel(
  channel?: string | null
): InstanceUpdateChannel {
  const lower = (channel ?? "").trim().toLowerCase();
  if (lower === "enhanced" || lower === "enhanced_dev" || lower === "unmanaged") {
    return lower;
  }
  return "auto";
}

export function normalizeGcPreset(preset?: GcPreset | string): GcPreset {
  return preset === "auto-zgc" || preset === "zgc" || preset === "g1-lowpause"
    ? preset
    : "default";
}

const GC_COLLECTOR_FLAGS = new Set([
  "-XX:+UseG1GC",
  "-XX:-UseG1GC",
  "-XX:+UseZGC",
  "-XX:-UseZGC",
  "-XX:+UseSerialGC",
  "-XX:-UseSerialGC",
  "-XX:+UseParallelGC",
  "-XX:-UseParallelGC",
  "-XX:+UseParallelOldGC",
  "-XX:-UseParallelOldGC",
  "-XX:+UseConcMarkSweepGC",
  "-XX:-UseConcMarkSweepGC",
  "-XX:+UseShenandoahGC",
  "-XX:-UseShenandoahGC",
  "-XX:+UseEpsilonGC",
  "-XX:-UseEpsilonGC",
  "-Xincgc",
]);

function tokenizeJvmArgsPreservingQuotes(raw: string): string[] {
  const tokens: string[] = [];
  let cur = "";
  let inQuotes = false;
  for (let i = 0; i < raw.length; i++) {
    const ch = raw[i];
    if (ch === '"') {
      inQuotes = !inQuotes;
      cur += ch;
    } else if (/\s/.test(ch) && !inQuotes) {
      if (cur.length > 0) {
        tokens.push(cur);
        cur = "";
      }
    } else {
      cur += ch;
    }
  }
  if (cur.length > 0) tokens.push(cur);
  return tokens;
}

export function stripGcCollectorFlagsFromExtraArgs(raw: string): string {
  return tokenizeJvmArgsPreservingQuotes(raw)
    .filter((tok) => !GC_COLLECTOR_FLAGS.has(tok))
    .join(" ");
}

export function applyGcPresetToExtraArgs(raw: string, nextPreset: GcPreset): string {
  if (nextPreset === "zgc" || nextPreset === "g1-lowpause") {
    return stripGcCollectorFlagsFromExtraArgs(raw);
  }
  if (nextPreset === "auto-zgc") {
    return raw;
  }
  return raw.trim().length === 0 ? "-XX:+UseG1GC" : raw;
}

// Match Windows `src-tauri/src/launcher.rs` (`split_args`) quoting rules:
// only double quotes `"` toggle quote mode, so apostrophes `'` in Windows paths
// (e.g. `C:\O'Brien`) stay literal and are not mis-split or treated as unterminated quotes.
function splitJvmArgTokens(raw: string): string[] {
  const tokens: string[] = [];
  let cur = "";
  let inQuotes = false;
  for (let i = 0; i < raw.length; i++) {
    const ch = raw[i];
    if (ch === '"') {
      inQuotes = !inQuotes;
    } else if (/\s/.test(ch) && !inQuotes) {
      if (cur.length > 0) {
        tokens.push(cur);
        cur = "";
      }
    } else {
      cur += ch;
    }
  }
  if (cur.length > 0) tokens.push(cur);
  return tokens;
}

function findExactJvmPropToken(tokens: string[], propKey: string): string | null {
  const bare = `-D${propKey}`;
  const prefix = `-D${propKey}=`;
  let matched: string | null = null;
  for (const tok of tokens) {
    if (tok === bare || tok.startsWith(prefix)) {
      matched = tok;
    }
  }
  return matched;
}

export interface PerfFlagOverrides {
  wasapiMode: string | null;
  windowsRawKeyboard: string | null;
  audioDiagnostics: string | null;
}

export function getPerfFlagOverrides(instance: GameInstance): PerfFlagOverrides {
  const tokens: string[] = [];
  for (const mod of instance.mods) {
    if (!mod.enabled) continue;
    for (const arg of mod.extraJvmArgs) {
      tokens.push(...splitJvmArgTokens(arg));
    }
  }
  tokens.push(...splitJvmArgTokens(instance.jvmExtraArgs || ""));
  return {
    wasapiMode: findExactJvmPropToken(tokens, "beatoraja.wasapiMode"),
    windowsRawKeyboard: findExactJvmPropToken(tokens, "beatoraja.windowsRawKeyboard"),
    audioDiagnostics: findExactJvmPropToken(tokens, "beatoraja.audioDiagnostics"),
  };
}

export function hasExplicitGcCollectorFlag(instance: GameInstance): boolean {
  for (const mod of instance.mods) {
    if (!mod.enabled) continue;
    for (const arg of mod.extraJvmArgs) {
      if (splitJvmArgTokens(arg).some((tok) => GC_COLLECTOR_FLAGS.has(tok))) {
        return true;
      }
    }
  }
  return splitJvmArgTokens(instance.jvmExtraArgs || "").some((tok) =>
    GC_COLLECTOR_FLAGS.has(tok)
  );
}

export interface LauncherData {
  language: Language | null;
  activeInstanceId: string | null;
  instances: GameInstance[];
  globalCustomJavaPath: string | null;
  updateMirrorBaseUrl?: string | null;
  modFeeds?: ModFeedSource[];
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
  gcPreset?: GcPreset;
  updateChannel?: InstanceUpdateChannel;
  wasapiMode?: WasapiMode;
  windowsRawKeyboard?: boolean;
  audioDiagnostics?: boolean;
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
  loadKind?: "javaagent" | "host-mod-spi" | "ir-plugin" | string;
  sourceFeedId?: string | null;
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

export interface CoreJarCapabilities {
  wasapiMode: boolean;
  windowsRawKeyboard: boolean;
  audioDiagnostics: boolean;
  lr2Mode: boolean;
  syncScoring: boolean;
  drawLongNoteEnd: boolean;
  normalizeVolume: boolean;
  skipDecideScreen: boolean;
  enableHttp: boolean;
  downloadSource: boolean;
  defaultDownloadUrl: boolean;
  downloadDirectory: boolean;
  obsWs: boolean;
  discordRpc: boolean;
  clipboardScreenshot: boolean;
  hostModSpi?: boolean;
  irConnection?: boolean;
  multiRuleIr?: boolean;
}

export interface ModFeedSource {
  id: string;
  name: string;
  url: string;
  enabled: boolean;
  trust: "official" | "third_party" | string;
}

export interface ModFeedEntry {
  id: string;
  name: Record<string, string>;
  subtitle: Record<string, string>;
  version: string;
  channel: string;
  loadKind: "javaagent" | "host-mod-spi" | "ir-plugin" | string;
  installDir: string;
  fileName: string;
  requiredCapabilities: string[];
  enhancedCapabilities?: string[];
  supportedClients: string[];
  minHostApiVersion?: number | null;
  downloadUrl: string;
  sha256: string;
  sizeBytes: number;
  releaseNotesUrl?: string | null;
  enabledByDefault?: boolean;
}

export interface ModFeedEntryView {
  feedId: string;
  feedName: string;
  feedHost: string;
  trust: "official" | "third_party" | string;
  stale: boolean;
  entry: ModFeedEntry;
  compatible: boolean;
  missingCapabilities: string[];
  validationError: string | null;
  installedVersion: string | null;
  installedEnabled: boolean | null;
  updateAvailable: boolean;
  sourceConflict: boolean;
  conflictFeedId: string | null;
  instanceId: string;
}

export interface ModFeedsCheckResult {
  feeds: ModFeedSource[];
  entries: ModFeedEntryView[];
  errors: string[];
  capabilities: CoreJarCapabilities;
}

export interface ModInstallResult {
  ok: boolean;
  feedId: string;
  modId: string;
  version: string;
  loadKind: string;
  installedPath: string;
  enabled: boolean;
  sha256: string;
}

export const EMPTY_CORE_CAPABILITIES: CoreJarCapabilities = {
  wasapiMode: false,
  windowsRawKeyboard: false,
  audioDiagnostics: false,
  lr2Mode: false,
  syncScoring: false,
  drawLongNoteEnd: false,
  normalizeVolume: false,
  skipDecideScreen: false,
  enableHttp: false,
  downloadSource: false,
  defaultDownloadUrl: false,
  downloadDirectory: false,
  obsWs: false,
  discordRpc: false,
  clipboardScreenshot: false,
  hostModSpi: false,
  irConnection: false,
  multiRuleIr: false,
};

export const DEFAULT_FALLBACK_CORE_CAPABILITIES: CoreJarCapabilities = {
  ...EMPTY_CORE_CAPABILITIES,
};

export interface CoreJarInfo {
  fileName: string;
  relPath: string;
  sizeBytes: number;
  modifiedAt: string;
  variant: "beatoraja" | "lr2oraja" | "endlessdream" | "arena" | "custom";
  displayName: string;
  mainClass: string | null;
  builtinIrs: BuiltinIrInfo[];
  hasDesktopLauncher?: boolean;
  usesLibDir?: boolean;
  capabilities?: CoreJarCapabilities;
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

export interface ZgcProbeResult {
  supported: boolean;
  javaExe: string;
  version: string;
  reason: string | null;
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

// BAT files and older presets may name the same JAR differently from the directory scan.
// Keep the original path for the native launcher. Fold separators only for UI comparison.
export function resolveCoreFile(directory: string, jar: string): string {
  if (!jar) return "";
  return /^(?:[a-z]:[\\/]|[\\/]{2})/i.test(jar)
    ? jar
    : directory.replace(/[\\/]+$/, "") + "/" + jar;
}

export function coreKey(path: string): string {
  return path.replaceAll("\\", "/").replace(/\/(?:\.\/|\/)*/g, "/").toLowerCase();
}

export function resolveCoreCapabilitiesFromScan(
  gameDir: string,
  selectedCoreJar: string | null | undefined,
  scan: GameScanResult | null
): CoreJarCapabilities | null {
  if (!selectedCoreJar || !scan?.coreJars?.length) return null;
  const targetFile = resolveCoreFile(gameDir, selectedCoreJar);
  if (!targetFile) return null;
  const targetKey = coreKey(targetFile);
  const match = scan.coreJars.find(
    (jar) => coreKey(resolveCoreFile(gameDir, jar.relPath)) === targetKey
  );
  return match?.capabilities ?? null;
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

export interface PluginUiDescriptor {
  modId: string;
  pluginId: string;
  version: string;
  name: Record<string, string>;
  subtitle: Record<string, string>;
  icon: string | null;
  iconSvg: string | null;
  entry: string;
  jarPath: string;
  pluginDir: string;
  permissions: string[];
  enabled: boolean;
}

export interface PluginContextPayload {
  schemaVersion: number;
  instanceId: string;
  instanceName: string;
  gameDir: string;
  pluginDir: string;
  jarPath: string;
  modId: string;
  modEnabled: boolean;
  gameRunning: boolean;
  lanIp: string;
}

export interface PluginBridgeContext extends PluginContextPayload {
  theme: "light" | "dark";
  language: Language;
  cssVars: Record<string, string>;
}

export interface LocalTableFolder {
  name: string;
  order: number;
  songCount: number;
}

export interface LocalTableInfo {
  key: string;
  tag: string;
  name: string;
  url: string;
  folders: LocalTableFolder[];
}

export interface PluginHttpRequest {
  url: string;
  method?: string;
  headers?: Record<string, string>;
  body?: unknown;
  timeoutMs?: number;
}

export interface PluginHttpResponse {
  ok: boolean;
  status: number;
  statusText: string;
  body: string;
  json: unknown | null;
}

// === Online Installer, Incremental Updater & Self-Updater ===

export interface UpdaterProgressEvent {
  scope: string;
  stage: string;
  message: string;
  currentBytes: number;
  totalBytes: number;
  percent: number;
}

export interface ManifestFileEntry {
  path: string;
  sha256: string;
  size: number;
}

export interface EnhancedComponentManifest {
  version: string;
  asset: string;
  size: number;
  sha256: string;
  fileListSha256?: string | null;
  coreJarPath?: string | null;
  managedFiles: ManifestFileEntry[];
  seedFiles: ManifestFileEntry[];
  preservePaths: string[];
  ensureDirs: string[];
}

export interface EnhancedManifest {
  schemaVersion: number;
  channel: string;
  repo: string;
  platform: string;
  tag: string;
  buildId: number;
  gameVersion: string;
  commitSha: string;
  publishedAt: string;
  minLauncherVersion: string;
  components: {
    core: EnhancedComponentManifest;
    deps: EnhancedComponentManifest;
    runtime: EnhancedComponentManifest;
  };
  protectedPaths: string[];
  ensureDirs: string[];
  notes?: string | null;
}

export interface LauncherManifest {
  schemaVersion: number;
  repo: string;
  channel: string;
  platform: string;
  tag: string;
  version: string;
  commitSha: string;
  publishedAt: string;
  asset: string;
  size: number;
  sha256: string;
  notes?: string | null;
}

export interface InstalledComponentState {
  version: string;
  sha256: string;
  managedFiles: ManifestFileEntry[];
}

export interface InstalledEnhancedState {
  schemaVersion: number;
  buildId: number;
  gameVersion: string;
  tag: string;
  commitSha: string;
  installedAt: string;
  components: {
    core: InstalledComponentState;
    deps: InstalledComponentState;
    runtime: InstalledComponentState;
  };
}

export interface EnhancedAssetUrls {
  core: string;
  deps: string;
  runtime: string;
}

export interface EnhancedUpdateCheckResult {
  updateAvailable: boolean;
  launcherTooOld: boolean;
  downgradeBlocked: boolean;
  currentLauncherVersion: string;
  installedState: InstalledEnhancedState | null;
  manifest: EnhancedManifest;
  assetUrls: EnhancedAssetUrls;
  releaseNotes?: string | null;
  releaseHtmlUrl: string;
  releaseFeed?: ReleaseFeedInfo;
}

/** Where the remote release metadata of a check result came from. */
export interface ReleaseFeedInfo {
  source: "network" | "cache" | "notModified" | "staleCache" | "manifestFallback" | string;
  fetchedAt?: number | null;
  rateLimited: boolean;
  rateLimitResumeAt?: number | null;
  prereleaseNotChecked: boolean;
}

export interface InstallConflict {
  path: string;
  localSha256: string | null;
  expectedSha256: string | null;
  targetSha256: string | null;
  reason: string;
}

export interface EnhancedUpdatePlan {
  mode: string;
  targetBuildId: number;
  targetTag: string;
  installedBuildId: number | null;
  installedTag: string | null;
  launcherTooOld: boolean;
  downgradeBlocked: boolean;
  currentLauncherVersion: string;
  minLauncherVersion: string;
  componentsToDownload: string[];
  totalDownloadBytes: number;
  conflicts: InstallConflict[];
  filesToReplace: string[];
  filesToCreate: string[];
  filesToDelete: string[];
  seedFilesToCreate: string[];
  seedFilesPreserved: string[];
  preservedLegacyCores: string[];
  ensureDirs: string[];
  pendingRecovery: boolean;
  looksLikeBetaOrCustomDir?: boolean;
  betaDirRequiresExplicitChannel?: boolean;
}

export interface EnhancedApplyResult {
  mode: string;
  appliedBuildId: number;
  appliedTag: string;
  installedState: InstalledEnhancedState;
  instance: GameInstance;
  launcherData: LauncherData;
  componentsDownloaded: string[];
  filesWritten: number;
  filesDeleted: number;
  seedFilesCreated: number;
  seedFilesPreserved: number;
  rollbackAvailable: boolean;
}

export interface RollbackResult {
  restoredFiles: number;
  removedFiles: number;
  restoredBuildId: number | null;
  restoredTag: string | null;
  removedState: boolean;
}

export interface LauncherUpdateCheckResult {
  updateAvailable: boolean;
  currentVersion: string;
  manifest: LauncherManifest;
  assetUrl: string;
  releaseHtmlUrl: string;
  releaseFeed?: ReleaseFeedInfo;
}

export interface LauncherSelfUpdateResult {
  version: string;
  tag: string;
  stagedNewPath: string;
  backupPath: string;
  relaunchSpawned: boolean;
}

export interface BundledRuntimeStatusResult {
  bundledExists: boolean;
  bundledHomeDir: string;
  installTargetDir: string;
  updateAvailable: boolean;
  installedRuntimeVersion: string | null;
  latestTag: string;
  latestBuildId: number;
  latestRuntimeVersion: string;
  runtimeAssetName: string;
  runtimeSizeBytes: number;
  runtimeAssetUrl: string;
  manifest: EnhancedManifest;
  expectedJavaMajor: number;
  targetCorePlayJavaMajor: number | null;
  targetCoreConfigJavaMajor: number | null;
  targetCoreRequiresJavafxWeb: boolean;
  targetCoreCompatibilityWarning: string | null;
  downgradeBlocked?: boolean;
  installedBuildId?: number | null;
  releaseFeed?: ReleaseFeedInfo;
}

export interface StandaloneRuntimeInstallResult {
  runtimeDir: string;
  tag: string;
  runtimeVersion: string;
  filesWritten: number;
  installedRuntime: JavaRuntimeInfo;
  compatibleWithPlay: boolean;
  playIncompatibilityReason: string | null;
  compatibleWithConfig: boolean;
  configIncompatibilityReason: string | null;
}

export interface OfflineBundleComponentStatus {
  name: string;
  asset: string;
  expectedSize: number;
  required: boolean;
  found: boolean;
  sizeMatches: boolean;
}

export interface OfflineEnhancedInspectResult {
  bundleDir: string;
  manifest: EnhancedManifest;
  plan: EnhancedUpdatePlan;
  components: OfflineBundleComponentStatus[];
  sha256sumsPresent: boolean;
  readyToApply: boolean;
  missingOrMismatched: string[];
}

export interface StartupUpdateAlert {
  gameUpdate: boolean;
  launcherUpdate: boolean;
  runtimeUpdate: boolean;
}

export function hasEnhancedCoreOrDepsUpdate(res: EnhancedUpdateCheckResult): boolean {
  const st = res.installedState;
  if (!st || res.downgradeBlocked) return false;
  const curCore = st.components.core;
  const curDeps = st.components.deps;
  const nextCore = res.manifest.components.core;
  const nextDeps = res.manifest.components.deps;
  return (
    curCore.version !== nextCore.version ||
    curCore.sha256 !== nextCore.sha256 ||
    curDeps.version !== nextDeps.version ||
    curDeps.sha256 !== nextDeps.sha256
  );
}

export function resolveUpdatesNavAlert(
  alert: StartupUpdateAlert
): "danger" | "warn" | undefined {
  if (alert.gameUpdate || alert.launcherUpdate) return "danger";
  if (alert.runtimeUpdate) return "warn";
  return undefined;
}
