# RajaLauncher Plugin UI Extension Specification (v1)

RajaLauncher acts as a **generic Plugin UI Extension Host** for beatoraja / LR2oraja / Endless Dream JavaAgent mods. Any mod JAR placed inside a game directory (e.g. `mod/<plugin>/<plugin>.jar` or `mods/<plugin>.jar`) can bundle a self-contained HTML/CSS/JS settings & control UI directly inside the JAR. When the mod is enabled in RajaLauncher, its UI tab appears automatically in the launcher sidebar.

---

## 1. JAR Layout & Manifest (`META-INF/rajalauncher-plugin.json`)

To expose a launcher UI, a JavaAgent JAR (`Premain-Class` in `META-INF/MANIFEST.MF`) must include a JSON manifest at:

```text
META-INF/rajalauncher-plugin.json
```

### Example Manifest

```json
{
  "schemaVersion": 1,
  "id": "example.myplugin",
  "version": "1.0.0",
  "name": {
    "en": "My Plugin",
    "ja": "マイプラグイン",
    "zh": "我的插件"
  },
  "subtitle": {
    "en": "Short description shown as tooltip",
    "ja": "ツールチップに表示される説明",
    "zh": "鼠标悬停时显示的简短说明"
  },
  "icon": "sparkles",
  "iconSvg": null,
  "entry": "META-INF/launcher-ui/index.html",
  "dataDir": null,
  "permissions": [
    "plugin-data",
    "tables",
    "http-local",
    "open-url",
    "clipboard"
  ]
}
```

### Manifest Fields

| Field | Type | Required | Description |
|---|---|---|---|
| `schemaVersion` | `number` | Yes | Must be `1`. |
| `id` | `string` | Yes | Globally unique reverse-DNS plugin identifier (non-empty). |
| `version` | `string \| null` | No | Plugin UI version string. Falls back to `Implementation-Version` from `MANIFEST.MF` or `"0.0.0"`. |
| `name` | `Record<string, string>` | No | Localized sidebar tab labels (`"en"`, `"ja"`, `"zh"`). Falls back to `en`, first entry, or mod name. |
| `subtitle` | `Record<string, string>` | No | Localized short description. |
| `icon` | `string \| null` | No | Built-in Lucide icon name (e.g. `radio`, `puzzle`, `sparkles`, `music`, `sliders`, `globe`, `terminal`, `wrench`, `shield`, `activity`, `bar-chart`, `layout`, `layers`, `zap`, `bell`, `tv`, `headphones`, `gamepad-2`, `folder`, `settings`, `star`, `flame`, `cpu`, `database`, `wifi`, `qr-code`, `plug`). Defaults to `puzzle`. |
| `iconSvg` | `string \| null` | No | Optional inline `<svg ...>...</svg>` string rendered safely as an `<img>` data URI. |
| `entry` | `string` | Yes | Relative POSIX path inside the JAR to the entry HTML file (e.g. `META-INF/launcher-ui/index.html`). Must exist in the JAR; leading `/`, `\`, `.`, and `..` segments are rejected. |
| `dataDir` | `string \| null` | No | Optional relative path inside `gameDir` for plugin data files (e.g. `"mod/myplugin"`). Defaults to the JAR's parent directory. Absolute paths, drive letters, and `..` are rejected. |
| `permissions` | `string[]` | No | Declared host capabilities (see Section 3). |

---

## 2. Asset Serving & Sandboxing (`rajaplugin` Protocol)

RajaLauncher serves bundled plugin assets directly from the mod JAR through a custom Tauri URI scheme protocol (`rajaplugin`):

- **Windows (WebView2)**: `http://rajaplugin.localhost/<encoded_instance_id>/<encoded_mod_id>/<asset_path>?rajaNonce=<nonce>`
- **macOS / Linux**: `rajaplugin://localhost/<encoded_instance_id>/<encoded_mod_id>/<asset_path>?rajaNonce=<nonce>`

### Security Guarantees

1. **JAR Prefix Sandboxing**: Assets may only be read from inside the parent directory prefix of `entry` (e.g. `META-INF/launcher-ui/`). Requests targeting `META-INF/MANIFEST.MF`, `META-INF/rajalauncher-plugin.json`, `.class` files, or traversal paths (`..`, `%2e%2e`) are rejected with HTTP `400` or `403`.
2. **Iframe Isolation**: The plugin UI is mounted inside:
   ```html
   <iframe sandbox="allow-scripts allow-forms allow-downloads" />
   ```
   Without `allow-same-origin`, the plugin runs in an opaque origin and cannot access Tauri internals (`window.__TAURI_INTERNALS__`), host DOM, or other plugins.
3. **Nonce-Authenticated RPC**: Every `postMessage` between the iframe and host is validated against `iframe.contentWindow` and a per-mount 128-bit random `rajaNonce`.
4. **Offline-First**: Plugin UIs should bundle all CSS/JS/SVG assets inside the JAR with zero external CDN dependencies.

---

## 3. Permissions Model

Host bridge APIs require the corresponding permission in `manifest.permissions`:

| Permission | Enables | Security Boundary |
|---|---|---|
| `plugin-data` | `readDataFile`, `writeDataFile` | Strictly sandboxed inside resolved `pluginDir`. Rejects `..`, absolute paths, drive letters, and symlink escapes. Writes use atomic `.tmp` + rename. |
| `tables` | `listTables` | Read-only access to local `.bmt` difficulty tables ordered by `config_sys.json` `tableURL`. |
| `http-local` | `httpRequest` | Restricted to `http://` and `https://` targeting loopback (`127.0.0.1`, `localhost`, `::1`) or RFC1918 LAN IPs (`10.0.0.0/8`, `172.16.0.0/12`, `192.168.0.0/16`). Public internet hosts, link-local metadata IPs (`169.254.*`), and HTTP redirects are blocked. |
| `open-url` | `openExternal` | Host validates `http://` or `https://` protocol only before invoking the OS browser. |
| `clipboard` | `copyText` | Copies plain text to the system clipboard. |

`getContext`, `onContextChange`, `notify`, and `setModEnabled` are always available to mounted plugins.

---

## 4. Host Bridge API (`window.RajaLauncher`)

When RajaLauncher serves the plugin's entry HTML, it automatically injects a lightweight bootstrap script at the start of `<head>` exposing a frozen `window.RajaLauncher` object.

### Theming & CSS Variables

When `getContext()` resolves or `onContextChange` fires, the bootstrap script automatically synchronizes:
- `document.documentElement.classList` (`dark` class added in dark mode, removed in light mode)
- `document.documentElement.dataset.theme` (`"light"` or `"dark"`)
- All RajaLauncher Fluent CSS custom properties (`--bg-canvas`, `--bg-surface`, `--bg-surface-subtle`, `--bg-control`, `--border-subtle`, `--border-default`, `--text-primary`, `--text-secondary`, `--text-tertiary`, `--accent`, `--accent-hover`, `--accent-soft`, `--accent-text`, `--success-bg`, `--success-text`, `--warn-bg`, `--warn-text`, `--danger-bg`, `--danger-text`, `--shadow-card`, etc.) directly onto `document.documentElement.style`.

### Method Reference

#### `window.RajaLauncher.getContext(): Promise<PluginContext>`
Returns the current host and instance context:
```ts
interface PluginContext {
  schemaVersion: 1;
  theme: "light" | "dark";
  language: "zh" | "ja" | "en";
  cssVars: Record<string, string>;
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
```

#### `window.RajaLauncher.onContextChange(callback: (ctx: PluginContext) => void): () => void`
Subscribes to live host state changes (`theme`, `language`, `gameRunning`, `modEnabled`, and `cssVars`). Returns an unsubscribe function.

#### `window.RajaLauncher.readDataFile(relPath: string): Promise<string | null>`
*(Requires `"plugin-data"`)* Reads a UTF-8 file relative to `pluginDir`. Returns `null` if the file does not exist.

#### `window.RajaLauncher.writeDataFile(relPath: string, content: string): Promise<void>`
*(Requires `"plugin-data"`)* Atomically writes a UTF-8 file relative to `pluginDir`, creating missing parent subdirectories inside `pluginDir` as needed.

#### `window.RajaLauncher.listTables(): Promise<LocalTableInfo[]>`
*(Requires `"tables"`)* Lists local `.bmt` difficulty tables ordered by `config_sys.json` `tableURL`:
```ts
interface LocalTableInfo {
  key: string;
  tag: string;
  name: string;
  url: string;
  folders: Array<{
    name: string;
    order: number;
    songCount: number;
  }>;
}
```

#### `window.RajaLauncher.httpRequest(req: PluginHttpRequest): Promise<PluginHttpResponse>`
*(Requires `"http-local"`)* Performs a local/LAN HTTP request via the Rust host (avoiding browser CORS restrictions):
```ts
interface PluginHttpRequest {
  url: string;
  method?: string;                 // Default: "GET"
  headers?: Record<string, string>;
  body?: string | object | null;   // Objects are auto-serialized as JSON
  timeoutMs?: number;              // Clamped to 100..30000 ms (default: 5000)
}

interface PluginHttpResponse {
  ok: boolean;
  status: number;
  statusText: string;
  body: string;
  json: unknown | null;            // Parsed JSON if body is valid JSON, else null
}
```

#### `window.RajaLauncher.openExternal(url: string): Promise<void>`
*(Requires `"open-url"`)* Opens an `http://` or `https://` URL in the system default browser.

#### `window.RajaLauncher.copyText(text: string): Promise<void>`
*(Requires `"clipboard"`)* Copies plain text to the system clipboard.

#### `window.RajaLauncher.notify(message: string, isError?: boolean): Promise<void>`
Displays a native RajaLauncher floating toast notification.

#### `window.RajaLauncher.setModEnabled(enabled: boolean): Promise<boolean>`
Enables or disables this mod in the active game instance and persists `launcher_data.json`. Returns the new boolean enabled state.
