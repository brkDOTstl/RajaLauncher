// Run after npm run build with Playwright available locally or via NODE_PATH.
// Only the Vite preview origin is allowed. Tests never start Java or use personal profiles.
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { preview } from "vite";

const { chromium } = createRequire(import.meta.url)("playwright");
const output = resolve(process.argv[2] || "ui-evidence");
await mkdir(output, { recursive: true });
const server = await preview({ preview: { host: "127.0.0.1", port: 44971, strictPort: false }, logLevel: "error" });
const origin = "http://127.0.0.1:" + server.httpServer.address().port;
const browser = await chromium.launch({ headless: true, channel: process.env.CHROME_CHANNEL || "chrome" });
const report = { captures: [], errors: [], overflow: [], routeTimes: [] };
const makePage = async (locale, width, height) => {
  const p = await browser.newPage({ locale, viewport: { width, height }, reducedMotion: "reduce" });
  p.setDefaultTimeout(5000);
  p.on("pageerror", e => report.errors.push(e.message));
  await p.route("**/*", route => {
    if (new URL(route.request().url()).origin === origin) return route.continue();
    return route.abort();
  });
  return p;
};

async function capture(p, name) {
  await p.evaluate(() => document.fonts.ready);
  if (name !== "hover") await p.mouse.move(1, 1);
  const file = join(output, name + ".png");
  await p.screenshot({ path: file, animations: "disabled" });
  const bytes = await readFile(file);
  assert.equal(bytes.subarray(0, 8).toString("hex"), "89504e470d0a1a0a");
  const { width, height } = p.viewportSize();
  assert.equal(bytes.readUInt32BE(16), width);
  assert.equal(bytes.readUInt32BE(20), height);
  report.captures.push({ name, width, height });
  const overflow = await p.evaluate(() => {
    const nodes = document.querySelectorAll("main,main > div,aside .rail-link > span,.rail-lang span,dialog,.dialog-body,main h1,.desk-head,.launch-context button,.desk-page-header,.panel-row,.setting-row");
    return Array.from(nodes).filter(x => x.clientWidth > 0 && x.scrollWidth > x.clientWidth + 2)
      .map(x => [x.className || x.tagName, x.scrollWidth - x.clientWidth, x.textContent.slice(0, 25)]);
  });
  if (overflow.length) report.overflow.push({ name, overflow });
}
async function navigate(p, name) {
  const menu = p.locator(".desk-menu");
  if (await menu.isVisible()) await menu.click();
  const started = Date.now();
  await p.locator('[data-dest="' + name + '"]:visible').first().click();
  await p.locator('[data-view="' + name + '"] main h1').first().waitFor();
  await p.waitForTimeout(100);
  report.routeTimes.push([name, Date.now() - started]);
}

async function readOnlyPages() {
  for (const [width, height, lang] of [[1180,760,"zh-CN"],[960,640,"ja-JP"],[1280,800,"en-US"],[768,780,"zh-CN"],[375,812,"zh-CN"]]) {
    const p = await makePage(lang, width, height);
    await p.goto(origin);
    await p.locator(".launch-action:enabled").waitFor();
    const name = lang.slice(0,2) + "-" + width;
    const routes = await p.locator("aside .rail-link").evaluateAll(items => items.map(x => x.dataset.dest));
    for (const id of routes) {
      if (id !== "play") await navigate(p, id);
      await capture(p, name + "-" + id);
      if (width !== 1180) continue;
      if (id === "settings") {
        const buttons = p.locator("main .inline-flex.p-1 > button");
        for (let i=1; i < 4; i++) {
          await buttons.nth(i).click();
          await capture(p, name + "-settings-" + i);
        }
      }
      if (id === "library") {
        const buttons = p.locator("main .inline-flex.p-1 > button");
        for (let i=0; i < 2; i++) {
          await buttons.nth(i).click();
          await capture(p, name + "-library-" + i);
        }
      }
      if (id === "mods") {
        await p.locator("main [aria-expanded]").first().click();
        await capture(p, name + "-mod-details");
      }
      if (id === "logs") {
        await p.locator("main .desk-page-header button").nth(1).click();
        await capture(p, name + "-log-history");
      }
    }
    if (width < 920) {
      await p.locator(".desk-menu").click();
      await capture(p, name + "-navigation");
    }
    await p.close();
  }
}

async function interactions() {
  const p = await makePage("zh-CN",1180,760);
  await p.goto(origin);
  await p.locator(".launch-action:enabled").waitFor();
  const modal = p.locator("dialog");
  const close = () => p.keyboard.press("Escape");
  const context = p.locator(".launch-context button");
  const tools = p.locator("button.panel-row");
  await p.locator(".rail-prefs button").click();
  await capture(p,"light");
  await p.reload();
  await p.locator(".launch-action:enabled").waitFor();
  assert.equal(await p.locator("html").getAttribute("class") || "", "");
  await p.locator(".rail-prefs button").click();
  await p.locator("aside .rail-lang select").selectOption("ja");
  await p.locator('html[lang="ja"]').waitFor();
  await p.locator("aside .rail-lang select").selectOption("zh");
  await p.locator('html[lang="zh-CN"]').waitFor();
  await p.locator(".launch-action").hover();
  await capture(p,"hover");
  await p.keyboard.press("Tab");
  await p.locator(".version-link").focus();
  await capture(p,"focus");
  await p.keyboard.press("Enter");
  await capture(p,"cores");
  await close();
  assert(await p.locator(".version-link").evaluate(x => x === document.activeElement));
  await p.locator(".version-link").click();
  const picker = modal.locator(".desk-choice");
  await picker.nth(1).click();
  await p.locator('.release-label:text-is("0.4.0")').waitFor();
  assert.equal(await context.nth(1).locator("strong").innerText(), "自定义");
  await context.first().click();
  await capture(p,"players");
  await picker.nth(1).click();
  await context.first().getByText("NO NAME").waitFor();
  await context.first().click();
  await modal.getByRole("button",{name:"新建玩家"}).click();
  await modal.locator("input").first().fill("CON");
  await capture(p, "player-validation");
  assert(await modal.locator("form .fluent-btn-primary").first().isDisabled());
  await modal.locator("input").first().fill("test-profile");
  await modal.locator("input").nth(1).fill("昼夜");
  await modal.locator("form .fluent-btn-primary").first().click();
  await modal.getByText("昼夜").first().waitFor();
  await modal.getByRole("button",{name:"改名"}).click();
  await modal.locator("input").fill("夜明け");
  await modal.locator("form .fluent-btn-primary").first().click();
  await modal.getByText("夜明け").first().waitFor();
  await close();
  await context.nth(1).click();
  await modal.locator("input").fill("QA preset");
  await modal.locator("form .fluent-btn-primary").click();
  await modal.getByText("QA preset").waitFor();
  await capture(p,"presets");
  await modal.locator(".preset-entry").last().locator(".desk-icon").click();
  await modal.locator(".dialog-remove").click();
  assert.equal(await modal.getByText("QA preset").count(),0);
  await picker.first().click();
  await context.nth(1).getByText("Daily ED + Lumi").waitFor();
  await p.locator(".mode-select select").selectOption("shared-lowlatency");
  for (const sw of await p.locator('.desk-panel [role="switch"]').all()) {
    await sw.click();
    assert.equal(await sw.getAttribute("aria-checked"), "true");
  }
  await capture(p, "configured");
  await tools.nth(0).click();
  await capture(p,"addons");
  for (const sw of [modal.locator('[role="switch"]').first(),modal.locator('[role="switch"]').last()]) {
    const before = await sw.getAttribute("aria-checked");
    await sw.click();
    assert.notEqual(await sw.getAttribute("aria-checked"),before);
  }
  await close();
  await tools.nth(1).click();
  await capture(p, "chart-empty");
  assert(await modal.locator(".dialog-actions button").first().isDisabled());
  await modal.locator("input").fill("D:/Charts/preview.bms");
  assert(await modal.locator(".dialog-actions button").first().isEnabled());
  await close();
  await tools.nth(2).click();
  await modal.locator("pre").getByText(/java/).waitFor();
  await capture(p,"command");
  await close();
  await p.locator(".launch-foot button:last-child").click();
  await capture(p,"bat");
  await picker.first().click();
  await modal.waitFor({state:"detached"});
  await context.last().click();
  await p.locator('[data-view="runtime"] .desk-page-header').waitFor();
  await p.close();
}

// Exercise the real component handlers against a local, in-memory Tauri boundary.
// Never invoke a desktop command from browser QA.
async function nativeBoundary() {
  const p = await makePage("zh-CN",1180,760);
  await p.addInitScript(() => {
    let seq = 0;
    const callbacks = new Map();
    const listeners = {};
    const trace = window.__testTrace = [];
    const entry = { id:"example",name:"beatoraja",gameDir:"D:\\Games\\beatoraja",
      selectedCoreJar:"lib/beatoraja-0.9.0.jar",runtimeMode:"bundled",customJavaPath:null,
      jvmMaxMemMb:4096, jvmExtraArgs:"",processPriority:"above_normal",protectConfig:true,
      gcPreset:"auto-zgc",wasapiMode:"shared-lowlatency",windowsRawKeyboard:true,
      audioDiagnostics:false,mods:[],enabledIrPaths:[],extraIrDirs:[],presets:[],activePresetId:null };
    const profile = { id:"player1",name:"Player 1",hasScoreDb:true,scoreDbSize:0 };
    const scan = { gameDir:entry.gameDir,valid:true,players:[profile],coreJars:[
      { fileName:"beatoraja-0.9.0.jar",relPath:entry.selectedCoreJar,variant:"beatoraja",
        displayName:"beatoraja 0.9.0",sizeBytes:3273399,modifiedAt:"",builtinIrs:[] }],
      runtimes:[{source:"bundled",exists:true,version:"17.0.21",hasJavafx:true}],
      irPlugins:[],batFiles:[],discoveredMods:[],hasConfigSys:true,hasConfigBackup:false };
    const which = new URL(location.href).searchParams.get("fixture");
    if (which === "bat") entry.selectedCoreJar = ".\\Lib\\BEATORAJA-0.9.0.JAR";
    if (which === "absolute") entry.selectedCoreJar = entry.gameDir + "\\lib\\beatoraja-0.9.0.jar";
    if (which === "custom") entry.selectedCoreJar = "E:/Custom/alternate.jar";
    let attempt = 0;
    const alternate = { ...entry, id:"alternate", name:"Alternate", gameDir:"E:\\Games\\Alternate" };
    const otherState = {tag:"enhanced-v0.8.9",gameVersion:"0.8.9",buildId:1,installedAt:"2026-12-12",
      commitSha:"a".repeat(40),components:{core:{version:"043c3a36ab6d"},deps:{version:"f256ba9db41c"},runtime:{version:"b38b7ff9eb1c"}}};
    let installed = null;
    const emit = running => listeners["game-state"]?.({ payload:{ running,pid:running?123:null,mode:"play" } });
    window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener(){} };
    window.__TAURI_INTERNALS__ = {
      transformCallback(fn){ callbacks.set(++seq,fn);return seq; },
      unregisterCallback(id){callbacks.delete(id);},
      async invoke(cmd,args) {
        if (cmd === "plugin:event|listen") { listeners[args.event] = callbacks.get(args.handler); return args.handler; }
        if (cmd === "plugin:event|unlisten") return;
        if (cmd === "get_system_locale") return "zh-CN";
        if (cmd === "get_launcher_version_cmd") return "0.2.0";
        if (cmd === "get_enhanced_install_state_cmd") {
          return which==="multi" && args.gameDir.toLowerCase().startsWith("e:") ? otherState : installed;
        }
        if (which==="multi") {
          if(cmd==="scan_instance") trace.push(["scan",args.instanceId]);
          if(cmd==="rollback_enhanced_update_cmd"){
            trace.push(["rollback",args.gameDir]);
            await new Promise(ok=>setTimeout(ok,200));
            return {restoredFiles:1,removedFiles:0,restoredBuildId:null,restoredTag:null,removedState:true};
          }
          if(cmd==="check_enhanced_update_cmd") {
            trace.push(["check",args.gameDir]);
            await new Promise(ok=>setTimeout(ok,400));
          }
        }
        if (cmd === "check_enhanced_update_cmd") return {
          updateAvailable: !installed, currentLauncherVersion: "0.2.0", installedState: installed,
          launcherTooOld: false, downgradeBlocked: false, assetUrls: {}, releaseHtmlUrl: "",
          manifest: { gameVersion: "0.9.0", tag: "enhanced-v0.9.0", minLauncherVersion: "0.2.0",
            buildId: 1, components: { core: {coreJarPath: entry.selectedCoreJar} } }
        };
        if (cmd === "check_launcher_update_cmd") return {
          updateAvailable: false, currentVersion: "0.2.0", releaseHtmlUrl: "",
          manifest: {tag:"v0.2.0", version:"0.2.0",asset:"RajaLauncher.exe",size:7700000,sha256:"0".repeat(64)}
        };
        if (cmd === "plan_enhanced_update_cmd") return {
          mode: installed ? "up_to_date" : which === "conflict" ? "first_adoption_needs_confirm" : "fresh_install",
          targetBuildId:1, targetTag:"enhanced-v0.9.0", downgradeBlocked:false, launcherTooOld:false,
          componentsToDownload:installed?[]:["core","deps","runtime"], totalDownloadBytes:installed?0:263270854,
          conflicts:which === "conflict" ? [{path:"lib/beatoraja-0.9.0.jar",reason:"existing_untracked_differs",localSha256:"a".repeat(64),targetSha256:"b".repeat(64)}] : [],
          filesToReplace:which==="conflict"?[entry.selectedCoreJar]:[], filesToCreate:installed||which==="conflict"?[]:[entry.selectedCoreJar], filesToDelete:[],
          seedFilesToCreate:[], seedFilesPreserved:[], preservedLegacyCores:[], ensureDirs:[], pendingRecovery:which==="pending"
        };
        if (cmd === "apply_enhanced_update_cmd") {
          if (which !== "empty") throw new Error("An unapproved fixture attempted to install");
          await new Promise(ok=>setTimeout(ok,500));
          installed = {tag:"enhanced-v0.9.0",gameVersion:"0.9.0",buildId:1,installedAt:"2026-12-16",
            commitSha:"a".repeat(40),components:{core:{version:"043c3a36ab6d"},deps:{version:"f256ba9db41c"},runtime:{version:"b38b7ff9eb1c"}}};
          return {mode:"fresh_install",appliedTag:installed.tag,appliedBuildId:1, installedState:installed,
            instance:entry,launcherData:{language:null,activeInstanceId:entry.id,instances:[entry]},
            filesWritten:334,filesDeleted:0,seedFilesCreated:79,rollbackAvailable:false};
        }
        if (cmd === "get_launcher_data") {
          if (which === "failure" && !attempt++) throw new Error("Launcher data unavailable");
          if (which === "slow") await new Promise(ok => setTimeout(ok,800));
          return { language:null, activeInstanceId:entry.id, instances:which==="multi" ? [entry,alternate] : which === "empty" && !installed ? [] : [entry] };
        }
        if (cmd === "get_game_state") return {running:false};
        if (cmd === "list_plugin_uis") return [];
        if (cmd === "path_exists") return which === "multi" || (which !== "missing" && !args.path.includes("rollback"));
        if (cmd === "scan_instance") return which === "missing" ? {...scan,coreJars:[]} : scan;
        if (cmd === "read_sys_config_cmd") return {raw:{playername:profile.id}};
        if (cmd === "launch_game_cmd") { trace.push(args.req);emit(true);return 123; }
        if (cmd === "stop_game_cmd") { trace.push({mode:"stop"});emit(false);return; }
        throw new Error("Unexpected fixture command " + cmd);
      }
    };
  });
  await p.goto(origin + "?fixture=slow");
  await p.locator(".desk-wait").first().waitFor();
  await capture(p,"loading");
  await p.locator(".launch-action:enabled").waitFor();
  await capture(p,"enhanced");
  for (const [i,mode] of ["play","config","bms","autoplay","practice"].entries()) {
    if (i < 2) await p.locator(i ? ".config-action" : ".launch-action").click();
    else {
      await p.locator("button.panel-row").nth(1).click();
      await p.locator("dialog input").fill("D:/Charts/example.bms");
      await p.locator("dialog .dialog-actions button").nth(i-2).click();
    }
    await p.locator(".stop-action").waitFor();
    if (!i) await capture(p,"running");
    const last = await p.evaluate(()=>window.__testTrace.at(-1));
    assert.equal(last.mode,mode);
    assert.equal(last.instanceId,"example");
    assert.equal(last.bmsFile,i<2?null:"D:/Charts/example.bms");
    await p.locator(".stop-action").click();
    await p.locator(".config-action").waitFor();
  }
  assert.equal(await p.evaluate(()=>window.__testTrace.length),10);
  for (const variant of ["bat","absolute","custom"]) {
    await p.goto(origin + "?fixture=" + variant);
    await p.locator(".launch-action:enabled").waitFor();
    if (variant !== "custom") {
      assert.equal(await p.locator(".title-block h1").textContent(), "beatoraja");
      await p.locator(".version-link").click();
      assert.equal(await p.locator('.desk-choice[aria-pressed="true"]').count(), 1);
      await p.keyboard.press("Escape");
    }
    await p.locator(".launch-action").click();
    await p.locator(".stop-action").waitFor();
  }
  for (const state of ["missing","empty","failure"]) {
    await p.goto(origin + "?fixture="+state);
    await p.locator("main h1").waitFor();
    if (state==="missing") await p.locator(".launch-action:disabled").waitFor();
    await capture(p,state);
    if (state==="missing") assert(await p.locator(".launch-action").isDisabled());
    if (state==="failure") {
      await p.locator(".desk-empty button").first().click();
      await p.locator(".launch-action:enabled").waitFor();
    }
  }
  for (const state of ["empty","conflict","pending"]) {
    await p.goto(origin+"?fixture="+state);
    if (state === "empty") await p.locator(".welcome-scroll .launch-action").click();
    else await navigate(p,"updates");
    await p.locator(".channel-switch").waitFor();
    const buttons = p.locator(".channel-switch button");
    await buttons.nth(1).click();
    await p.getByRole("button",{name:"检查启动器更新"}).click();
    await p.getByText("当前 RajaLauncher 已是最新版本。").waitFor();
    if (state==="empty") await capture(p, "launcher-channel");
    await buttons.first().click();
    if (state === "empty") await p.locator("#update-folder").fill("D:/Games/beatoraja");
    await p.getByRole("button",{name:"检查最新版本"}).click();
    await p.getByText("enhanced-v0.9.0",{exact:true}).first().waitFor();
    const apply = p.getByRole("button",{name:"安装 / 应用更新"});
    if (state === "empty") {
      await capture(p, "install-plan");
      await apply.click();
      await p.locator(".is-setup .desk-head .desk-add:disabled").waitFor();
      await p.locator("aside [data-dest=play]:enabled").waitFor();
      await p.getByRole("button",{name:"前往开始游戏"}).click();
      await p.locator(".launch-action:enabled").waitFor();
      assert.equal(await p.locator(".title-block h1").textContent(),"beatoraja");
    } else {
      assert(await apply.isDisabled());
      await p.locator(".desk-updates").evaluate(x=>{ x.scrollTop = x.scrollHeight; });
      await capture(p, "plan-"+state);
    }
  }
  await p.goto(origin + "?fixture=multi");
  await p.locator(".launch-action:enabled").waitFor();
  await navigate(p,"updates");
  const picker = p.locator(".installation-select select");
  const inspect = p.getByRole("button",{name:"检查最新版本"});
  await inspect.click();
  await p.locator(".installation-select select:disabled").waitFor();
  await p.locator(".installation-select select:enabled").waitFor();
  assert.equal(await picker.inputValue(),"example");
  await p.locator("#update-folder").fill("e:/games/alternate/");
  await p.getByRole("button",{name:"回滚上次更新"}).click();
  await p.getByRole("button",{name:"确认回滚"}).click();
  await p.locator(".installation-select select:enabled").waitFor();
  await inspect.click();
  await p.locator(".installation-select select:enabled").waitFor();
  const history = await p.evaluate(()=>window.__testTrace);
  assert(history.some(([kind,path])=>kind==="check" && path==="E:\\Games\\Alternate"));
  assert(history.some(([kind,path])=>kind==="rollback" && path==="E:\\Games\\Alternate"));
  assert(!history.some(([kind,id])=>kind==="scan" && id==="alternate"));
  assert.equal(await picker.inputValue(),"example");
  await navigate(p,"play");
  await p.locator(".launch-action:enabled").waitFor();
  await p.close();
}

try {
  await interactions();
  await nativeBoundary();
  await readOnlyPages();
  assert.deepEqual(report.errors, []);
  assert.deepEqual(report.overflow, [], "Review unexpected horizontal overflow");
  console.log("Verified",report.captures.length,"captures.",report.overflow.length,"pages with possible overflow.");
  if (report.overflow.length) console.log(JSON.stringify(report.overflow).slice(0,1600));
} finally {
  await writeFile(join(output,"qa.json"),JSON.stringify(report,null,2));
  await browser.close();
  await server.close();
}
