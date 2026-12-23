# In-Game MOD UI Extension Specification (Draft v1)

> **Status**: Draft for D1/D2 review (approved to draft in `#general #684`).  
> **Companion spec**: [PLUGIN_UI_SPEC.md](PLUGIN_UI_SPEC.md) (v1 remains **unchanged** and fully backward-compatible).

---

## 1. Scope & Version Compatibility Boundary

This specification extends the `RajaLauncher` plugin ecosystem so **Enhanced (`beatoraja-perf`)** can expose MOD settings directly inside its native libGDX **Scene2D ESC menu** (`View.MODS`: active MOD list → per-MOD detail settings page), while keeping other game builds completely untouched:

- **Enhanced (`beatoraja-perf`)**: renders `View.MODS` using native Scene2D widgets (`toggle`, `slider`, `stepper`, `select`, `action`, `status`). **Zero JavaFX, zero WebView/iframe, zero `TextField`.**
- **Original beatoraja / Endless Dream / other builds**: **not modified.** MODs continue providing their own built-in UI (hotkey overlay, tray, local web console, etc.) alongside `RajaLauncher`'s web Plugin UI Host (`PLUGIN_UI_SPEC.md` v1).
- **Single source of truth**: the in-game menu does **not** store a parallel copy of MOD settings. It reads and writes the MOD's own live API or config file so the MOD's own UI, `RajaLauncher`, and the in-game menu stay consistent.

---

## 2. Runtime-Confirmed Loaded Semantics

**Scanning a JAR in `mod/` or `mods/` MUST NOT be treated as "loaded".**

1. Only MODs **confirmed loaded in the running JVM session** (for example via runtime agent registration, JVM `Instrumentation` / `-javaagent` load list matched to the JAR, or explicit startup handshake) are eligible to show as **Loaded / Active** with interactive settings.
2. Each entry is keyed by a stable reverse-DNS `id` (never by list index or display name).
3. Loaded MODs **without** an `inGameMenu` descriptor remain visible in the list as read-only rows displaying their name/version/loaded status and a fallback hint (e.g. `"Use this MOD's own UI or RajaLauncher"`).
4. Discovered-but-not-loaded JARs on disk are either omitted from the active menu or clearly separated in a read-only `"Not loaded in this session"` section; their settings controls are **never** opened as live controls.

---

## 3. Discovery & Backward-Compatible Manifest Location

A MOD may declare native in-game controls in either of two places (optional extension):

1. **Preferred (when the MOD already ships a `RajaLauncher` web UI)**: add an optional `"inGameMenu"` object inside `META-INF/rajalauncher-plugin.json`. Existing v1 parsers ignore unknown fields cleanly; the launcher's web `entry` remains untouched.
2. **Standalone (when the MOD has no launcher web UI)**: ship `META-INF/raja-ingame-ui.json` containing `{ "id": "...", "name": {...}, "inGameMenu": { ... } }` (same `inGameMenu` schema below).

**Precedence rule**: if `META-INF/rajalauncher-plugin.json` contains `inGameMenu`, it wins and `META-INF/raja-ingame-ui.json` is ignored (no partial merging between two conflicting descriptors). If `rajalauncher-plugin.json` is absent or omits `inGameMenu`, fall back to `META-INF/raja-ingame-ui.json`.

**Limits & uniqueness (fail-closed per MOD)**:
- Max descriptor size: `64 KiB` UTF-8 JSON.
- Max groups per MOD: `16`; max items per MOD: `128`; max options per `select`: `64`.
- **Duplicate `item.key` / `group.id` / `select.options[].value` within one descriptor**: descriptor fails validation and degrades **only that MOD** to a read-only error row.
- **Duplicate `id` across two loaded MODs**: neither entry silently shadows the other; mark both conflicting entries read-only with a duplicate-ID conflict error until resolved.
- Invalid/oversized descriptors MUST only degrade the affected MOD entry to an error status row; they MUST never prevent the ESC menu from opening.

---

## 4. Declarative `inGameMenu` Schema (v1)

```json
{
  "schemaVersion": 1,
  "fallbackUiHint": {
    "zh": "完整控制台请使用 MOD 自带网页或 RajaLauncher",
    "ja": "詳細管理は MOD 付属画面または RajaLauncher を使用してください",
    "en": "Use this MOD's own UI or RajaLauncher for full management"
  },
  "transport": {
    "type": "http-local",
    "stateUrl": "http://127.0.0.1:2626/api/ingame/state",
    "updateUrl": "http://127.0.0.1:2626/api/ingame/update",
    "timeoutMs": 800,
    "authHeader": null
  },
  "groups": [
    {
      "id": "general",
      "title": { "zh": "基础设置", "ja": "基本設定", "en": "General" },
      "items": [
        {
          "key": "acceptRequests",
          "type": "toggle",
          "label": { "zh": "开启点歌", "ja": "リクエスト受付", "en": "Accept requests" },
          "hint": { "zh": "关闭后观众端暂停接单", "ja": "OFF で新規受付を停止", "en": "Pause new requests" },
          "applyTiming": "immediate"
        },
        {
          "key": "maxQueueSize",
          "type": "stepper",
          "label": { "zh": "队列上限", "ja": "キュー上限", "en": "Max queue size" },
          "min": 1,
          "max": 50,
          "step": 1,
          "applyTiming": "immediate"
        },
        {
          "key": "overlayScale",
          "type": "slider",
          "label": { "zh": "挂件缩放", "ja": "オーバーレイ倍率", "en": "Overlay scale" },
          "min": 50,
          "max": 200,
          "step": 5,
          "unit": "%",
          "applyTiming": "immediate"
        },
        {
          "key": "sortMode",
          "type": "select",
          "label": { "zh": "排序方式", "ja": "並び順", "en": "Sort mode" },
          "options": [
            { "value": "fifo", "label": { "zh": "点歌顺序", "ja": "受付順", "en": "FIFO" } },
            { "value": "level", "label": { "zh": "难度", "ja": "難易度", "en": "Difficulty" } }
          ],
          "applyTiming": "immediate"
        },
        {
          "key": "queueStatus",
          "type": "status",
          "label": { "zh": "当前待播", "ja": "待機中", "en": "Queued" }
        },
        {
          "key": "clearQueue",
          "type": "action",
          "label": { "zh": "清空待播队列", "ja": "キューを消去", "en": "Clear queue" },
          "confirm": true,
          "applyTiming": "immediate"
        }
      ]
    }
  ]
}
```

### Supported Native Control Types (`items[].type`)

| Type | Value Type | Required Fields | Optional Fields |
|---|---|---|---|
| `toggle` | `boolean` | `key`, `label` | `hint`, `applyTiming`, `readOnly` |
| `slider` | `number` | `key`, `label`, `min`, `max`, `step` | `hint`, `unit`, `applyTiming`, `readOnly` |
| `stepper` | `number` | `key`, `label`, `min`, `max`, `step` | `hint`, `unit`, `applyTiming`, `readOnly` |
| `select` | `string \| number` | `key`, `label`, `options[]` (`value`, `label`) | `hint`, `applyTiming`, `readOnly` |
| `status` | read-only object `{ text, tone? }` | `key`, `label` | `hint` (`tone`: `neutral` \| `accent` \| `warn` \| `error`) |
| `action` | command trigger (no persistent value) | `key`, `label` | `hint`, `confirm` (`boolean`), `applyTiming` |

- `applyTiming`: `"immediate"` (default) | `"next_play"` | `"restart"`.
- Localized strings use `{ "ja"?, "en"?, "zh"? }` (per `#general #724/#727`: `AUTO` resolves any `ja*` language tag such as `ja` or `ja-JP` to `"ja"`, and all other locales default to `"en"` until additional UI locales are enabled; explicit user selection in the menu wins) with fallback order `activeLocale -> "en" -> "ja" -> first entry -> key/id`.
- Unknown `type` values MUST be rendered as disabled placeholder rows or skipped safely with a localized warning — never crash.
- No HTML, CSS, JavaScript, script expressions, or shell commands are permitted anywhere in `inGameMenu`.

---

## 5. Transport & Concurrency Safety

### 5.1 Primary (Recommended): `http-local`

Reuses the MOD's own running config/HTTP controller so **Enhanced and `RajaLauncher` never race to overwrite the same whole JSON file**.

- **Allowed hosts**: **loopback only** (`127.0.0.1`, `localhost`, `::1`). Public internet hosts, RFC1918 LAN targets, link-local metadata IPs (`169.254.*`), and HTTP redirects MUST be rejected by the game host.
- **Timeouts & size cap**: default read timeout is `800 ms`; final effective read timeout is `effectiveReadTimeoutMs = clamp(timeoutMs ?? 800, 100, 2000)`. Connect timeout is `min(400, effectiveReadTimeoutMs)` ms. Response body cap is `256 KiB`.
- **Optional `authHeader`**: name of an ephemeral loopback auth header if the MOD requires one (never persist plaintext secrets inside `inGameMenu`).
- **State contract (`GET stateUrl`)** — full snapshot of known keys:
  ```json
  {
    "revision": "rev-a91f",
    "values": {
      "acceptRequests": true,
      "maxQueueSize": 10,
      "overlayScale": 100,
      "sortMode": "fifo"
    },
    "status": {
      "queueStatus": { "text": "3 / 10", "tone": "accent" }
    }
  }
  ```
- **Update / Action contract (`POST updateUrl`, `Content-Type: application/json`)**:
  - Value edit (single-key patch, never whole-file replace):
    `{ "key": "maxQueueSize", "value": 12, "expectedRevision": "rev-a91f" }`
  - Action trigger:
    `{ "action": "clearQueue", "expectedRevision": "rev-a91f" }`
  - Response: `{ "ok": true, "revision": "rev-b02c", "values": { ... }, "status": { ... }, "message": "..." }`.
    - `values` and `status` in `POST` responses are **partial-merge maps** (only returned keys overwrite local UI state; returning the full map also works identically).
    - `revision` is an **opaque string** (equality comparison only — never parse as an integer or compare `<`/`>`).
    - On `409 Conflict` or `ok: false`, show `message` and trigger a fresh `GET` without silent overwrite.
    - **No automatic retry for `action`**: on timeout or transport error, report an unknown-outcome error and require the user to refresh/confirm before re-triggering manually.

### 5.2 Secondary (Fallback for MODs without a local HTTP server): `plugin-data`

```json
"transport": {
  "type": "plugin-data",
  "file": "config.json",
  "readOnly": false
}
```

- Strictly sandboxed inside the resolved `pluginDir` (same rules as `PLUGIN_UI_SPEC.md` Section 3: reject `..`, leading `/`, `\`, drive letters, UNC paths, and symlink/reparse escapes; `.json` files only, max `1 MiB`).
- **No `action` support**: `plugin-data` mode has no command handler. Any `type: "action"` item declared under `plugin-data` MUST be disabled (shown with an unsupported notice) and MUST **never** be written into the JSON config file as an ordinary key.
- **Patch-merge writes only**: read latest file → check `mtime`/hash against loaded snapshot → update **only** the declared `key` (preserve all unknown keys!) → atomic `.tmp` write + replace. On external modification mismatch, reload and surface a conflict notice instead of clobbering.
- Guidance: if a MOD is also edited live from `RajaLauncher` or its own web UI while running, prefer `http-local` over `plugin-data`.

---

## 6. Render-Thread, Async Epoch & UI Discipline

1. **No blocking I/O on the libGDX render thread**: all descriptor reads (lazy, cached by JAR path + mtime/size), `http-local` calls, and `plugin-data` file operations run on a dedicated bounded background executor (no unbounded thread creation).
2. **Stale response discarding & serialized write coalescing**:
   - Every async read/write carries `(sessionEpoch, modId, activePlayerId, requestSeq)` where `requestSeq` is monotonic per MOD. Responses whose context does not match or whose `requestSeq < latestAppliedSeq` (including an older `GET` arriving after a newer `POST` write) MUST be discarded without mutating UI state.
   - Writes for the same `modId` are **serialized** (at most one in-flight write per MOD). Rapid continuous slider/stepper drags coalesce pending edits for the same `key` to the **latest value only** instead of queuing every intermediate tick.
3. **Gesture safety**: while a slider or stepper is actively being dragged (`isDragging`), incoming poll/refresh updates MUST NOT snap the thumb back.
4. **Layout & `0px` stability**: status/error banners use the menu's fixed-height alert bar and in-place row updaters matching `7F` v2 design rules (no layout jumps, no `ScrollPane` resets on toggle/value refresh).
5. **Fail-soft isolation**: timeouts, connection refused (e.g., MOD server stopped), HTTP `4xx`/`5xx`, or malformed JSON show a localized inline error with a `Retry` button and leave the rest of the ESC menu fully responsive.

---

## 7. Phased Rollout & v1 Acceptance Gate

### v1 — Declarative JSON Single-MOD Closed Loop (Current Target)
Do **not** expand scope across many MODs or add Java SPI until **one real MOD** passes the full closed loop:
1. Runtime confirms the MOD is **loaded** in the running JVM (not merely present on disk).
2. `View.MODS` displays the MOD by its stable `id` with localized title and status.
3. Opening the MOD detail view asynchronously loads live values (with timeout) without stalling rendering.
4. Editing a setting persists via the MOD's own loopback/config path (single-key patch; no whole-file clobbering).
5. The MOD's **own UI** (and `RajaLauncher`, if present) reads back the exact same updated value.
6. Non-Enhanced builds (stock `beatoraja` / other forks) remain untouched and continue using the MOD's own UI.
7. Negative checks pass: missing/stopped backend times out cleanly, stale response after exit/player switch is discarded, malformed descriptor isolates cleanly, zero `javafx.*`/`TextField`/non-loopback requests.

### v2 — Optional Java SPI (Deferred)
Only introduce a minimal, exception-isolated `bms.player.beatoraja.menu.modapi` SPI later if a concrete MOD capability (e.g., live interactive song-request queue or custom key-canvas) genuinely cannot be expressed with declarative controls.

---

## 8. Extension Seam for Built-In Menu Updates

To keep future menu redesigns and third-party MOD additions decoupled (per `#general #685/#687`):

- The built-in menu exposes a single narrow seam: a reserved `View.MODS` sidebar entry backed by a registry/provider (list loaded MODs by stable `id`, open per-MOD detail sub-view, peel back one layer on `ESC`: `MOD detail -> View.MODS list -> View.ROOT -> close menu`).
- Third-party MODs never edit `InGameMenuOverlay` internals; menu visual redesigns keep rendering any `inGameMenu` v1 descriptor using the active theme's Scene2D widgets unchanged.

---

## 9. `RajaLauncher` Companion Alignment (Future, Non-Blocking)

- `src-tauri/src/plugins.rs` already deserializes `META-INF/rajalauncher-plugin.json` without rejecting extra optional fields, so v1 compatibility is preserved out of the box.
- Optional follow-up in `RajaLauncher`: add non-fatal validation warnings for `inGameMenu` (limits, allowed widget types, loopback-only URLs, relative `plugin-data` path) so MOD authors catch schema mistakes early without breaking web UI mounting.
