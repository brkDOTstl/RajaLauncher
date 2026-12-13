# RajaLauncher

**日本語** | [English](./README.en.md)

**beatoraja / LR2oraja / Endless Dream** 向けのモダンな Windows デスクトップランチャー＆統合管理ツールです。**Rust + Tauri v2 + React + TypeScript + Tailwind CSS v4** で構築されており、複数バリアントのコア切り替え、難易度表・曲データベースの高速更新、スキン編集＆リアルタイムプレビュー、JavaAgent MOD / IR 管理、動的プラグイン UI 拡張ホスト（Plugin UI Host）までを 1 つの軽量なアプリに集約しています。

UI は **日本語 / English / 简体中文** の 3 言語に対応（OS ロケール自動判定 + 即時切り替え）し、**ライト / ダークテーマ**をワンクリックで切り替えられます。

---

## ダウンロード & クイックスタート

### 1. リリースパッケージを選ぶ

[GitHub Releases](../../releases) では用途に応じて 2 種類の配布物を提供しています。

| ファイル | 内容 | おすすめの対象 |
| --- | --- | --- |
| **`RajaLauncher-v1.1.0-win64-with-runtime.zip`** *(推奨)* | `RajaLauncher.exe` + 同梱 **Java Full JRE（JavaFX 込み）**（`runtime/`）+ **ヘッドレス Everything エンジン**（`runtime/everything/`） | **Java の別途インストール不要ですぐ使いたい方**。任意の場所または beatoraja フォルダの横に展開して起動するだけで動作します |
| **`RajaLauncher.exe`** *(単体)* | ランチャー実行ファイルのみ | すでに `<game>/jre` やシステムに JavaFX 対応 JRE を導入済みの方、またはアップデート時の上書き用 |

```text
RajaLauncher/
├── RajaLauncher.exe
└── runtime/
    ├── bin/java.exe          # 同梱 Java Full JRE (JavaFX 込み)
    ├── release
    └── everything/
        └── Everything.exe    # 曲 DB 高速スキャン用ヘッドレス Everything
```

### 2. 起動とポータブルモード

1. `RajaLauncher-v1.1.0-win64-with-runtime.zip` を展開し、`RajaLauncher.exe` を起動します。
2. サイドバーの **「インスタンスを追加」** からお使いの beatoraja / LR2oraja / Endless Dream フォルダを選択します（`RajaLauncher.exe` を beatoraja フォルダ直下に配置している場合は初回起動時に自動登録されます）。
3. コア JAR・Java ランタイム・IR・MOD が自動検出されるため、そのまま **「起動」** を押してプレイを開始できます。

#### 設定ファイル（`launcher_data.json`）の保存先とポータブルモード

- **ポータブルモード**: `RajaLauncher.exe` と同じフォルダに以下のいずれかが存在する場合、`launcher_data.json` を `RajaLauncher.exe` と同じフォルダへ保存します。
  - `portable.flag`（空ファイルで可）
  - `beatoraja.jar` または `config_sys.json`（beatoraja フォルダ直下に配置した場合）
  - 既存の `launcher_data.json`
- **通常モード**: 上記に該当しない場合は `%APPDATA%\RajaLauncher\launcher_data.json` に保存します。

---

## 主な機能

### マルチインスタンス & コアバージョン管理（Play）
- **複数バリアント自動検出**: 同一ディレクトリ内の **Stock beatoraja / LR2oraja / Endless Dream / Arena** ビルド（`bms.player.beatoraja.MainLoader` を含む `.jar`）を自動判別し、ドロップダウンから即座に切り替えられます。
- **直接起動 / コンフィギュレータ起動**: レガシーな JavaFX 設定画面をスキップして直接ゲームを起動（`-s`）できるほか、ネイティブ設定画面の起動や、実際に実行される Java コマンドラインのプレビュー・コピーにも対応します。
- **クイックプリセット**: コア JAR・有効な MOD・有効な IR プラグインの組み合わせをプリセットとして保存し、ワンクリックで切り替えられます。
- **`.bat` 起動スクリプト自動インポート**: 既存の `.bat` 起動スクリプトを解析し、コア JAR・JVM 引数・`-javaagent` MOD 設定をワンクリックで取り込めます。
- **単曲クイック起動**: 任意の `.bms` / `.bme` / `.bml` / `.pms` / `.bmson` ファイルを指定して、プレイ・オートプレイ（`-a`）・プラクティス（`-p`）・リプレイ（`-r1`）を直接起動できます。

### 難易度表 & 曲ライブラリ管理（Library）
- **純 Rust 並列難易度表フェッチャー＆アップデーター**:
  - Windows システムプロキシおよび環境変数プロキシを自動認識します。
  - HTTP `308` リダイレクトやプロトコル跨ぎ（`http` ↔ `https`）リダイレクトに追従します。
  - beatoraja 互換の `.bmt` ファイル（GZIP 圧縮 LibGDX JSON、`sha256(url).bmt`）をアトミック書き込みで生成し、コンテンツハッシュによる変更検知と明確な上流エラー表示を行います。
  - 主要 BMS 難易度表のプリセットカタログ、検索・フィルタ（すべて / 未取得 / 更新あり）、一括チェック・一括更新に対応しています。
- **高速インクリメンタル `songdata.db` 更新**:
  - オプションのヘッドレス **Everything** 連携（`runtime/everything/Everything.exe` による管理者権限不要・タスクトレイ非表示の `bmsroot` 限定インデックス、またはシステム稼働中の Everything IPC）により差分スキャンを高速化します。
  - Everything が利用できない環境では、マルチスレッド Rust（Rayon）並列スキャナーへ自動フォールバックします。
  - 登録曲数・フォルダ数・`bmsroot` ごとの曲数統計をリアルタイム表示します。
- **`.zip` BMS パックインポーター**: 選択した `bmsroot` フォルダへ BMS アーカイブ（`.zip`）を直接展開・追加できます。

### スキンカスタマイザー & リアルタイムパーツプレビュー（Skins）
- プレイヤープロファイルごとに `skin/` 内の `.luaskin` / `.json` / `.lr2skin` をスキャンして一覧表示します。
- スキンスロットの割り当て、カスタムオプション、オフセット（`X` / `Y` / `W` / `H` / `R` / `A`）、カスタムパーツ素材（ノーツ・ボム・判定文字・レーンカバー等）を編集できます。
- リアルタイム **Canvas プレイフィールド / スプライトシートプレビュー**を備え、パーツ切り替え結果をその場で視覚的に確認できます。

### JavaAgent MOD & IR 管理（Mods / IR）
- **デカップル型 JavaAgent MOD マネージャー**: ゲームディレクトリ内の JAR マニフェスト（`Premain-Class`）を自動スキャンし、外部エージェント JAR の追加にも対応します。コア JAR とは独立して各 MOD の有効 / 無効、エージェント引数、追加クラスパス、追加 JVM オプション、起動前コンパニオンプロセス（終了時自動クリーンアップ対応）を管理できます。
- **非破壊 IR プラグイン管理**: `ir/`（および追加 IR フォルダ）内の `.jar` だけでなく、拡張子リネームで無効化された `.jarr` / `.disabled` プラグインもファイルをリネームせず明示的な `-cp` 指定で安全にオン / オフできます。
- **IR 認証情報エディタ & ログインテスト**: beatoraja の `CipherUtils` と互換性のある AES 暗号化で `cuserid` / `cpassword` を編集・保存でき、重複エントリの整理、各 IR 公式サイトへのショートカット、実クラスを用いた `IRConnection.login()` 接続テストが行えます。

### プラグイン UI 拡張システム（Plugin UI Host）
- **ランチャー本体に個別 MOD の UI をハードコードしない拡張アーキテクチャ**: 有効化された各 JavaAgent MOD の JAR 内に `META-INF/rajalauncher-plugin.json` が含まれている場合、起動時および MOD の有効 / 無効切り替え時に自動検出し、サンドボックス化された `rajaplugin://` プロトコル＋`window.RajaLauncher` ブリッジ経由でサイドバーへ動的にタブを組み込みます。MOD を無効化または削除すると UI タブも自動的にアンロードされます。
- サードパーティ製 MOD がプラグイン UI を同梱するための仕様は [`PLUGIN_UI_SPEC.md`](./PLUGIN_UI_SPEC.md) に定義しています。
- 最初の公式対応リファレンスプラグインとして、[**Beatoraja-Song-Request**](https://github.com/brkDOTstl/Beatoraja-Song-Request)（`v1.1.0+` / `songrequest.jar`）が自身のランチャー用管理 UI（QR・OBS オーバーレイ・難易度表・ルール設定等）を JAR 内に同梱しています。

### ランタイム・ゲーム設定 & コンフィグ保護（Settings / Runtime / Logs）
- **Java ランタイム管理**: 同梱ランタイム（`./runtime`）、ゲーム内 JRE（`<game>/jre`）、カスタム `java.exe`、システム Java（`JAVA_HOME` / `PATH`）を自動検出し、JavaFX モジュールの有無を検証します。JVM 最大ヒープメモリ（`-Xmx`）、追加 JVM 引数、Windows プロセス優先度（通常 / 通常以上 / 高）を設定できます。
- **非破壊設定エディタ & Config Guard**: 末尾カンマを含む LibGDX JSON を安全にパースし、Windows の実オーディオデバイス列挙、画面・音声・プレイヤー・Endless Dream 拡張設定を編集できます。**Config Guard** を有効にすると、Stock `beatoraja.jar` 起動時などに失われやすい `config_sys.json` の Endless Dream 拡張フィールドを自動バックアップ・復元します。
- **メンテナンスツール & ライブコンソール**: `player/<id>/score.db`（および `scoredatalog.db` / `scorelog.db` / `config_player.json`）のタイムスタンプ付きバックアップ、クラッシュ後に残る `*.lck` ロックファイルの削除、ゲームプロセスの `stdout` / `stderr` リアルタイムログ表示、`beatoraja_log.xml` / `endlessdream.log` などのログビューアを備えています。

---

## ソースからのビルド

### 動作・ビルド要件

- **Windows 10 / 11（64-bit）** + **Microsoft Edge WebView2 Runtime**（Windows 11 および最新の Windows 10 には標準搭載）
- **Node.js 20 以上**
- **Rust（stable）** + **Visual Studio C++ Build Tools（MSVC）**

> **同梱リソースについて**: `src-tauri/resources/raja-helpers.jar` はリポジトリに含まれているため、Java ヘルパーを別途ビルドしなくても `cargo build` がそのまま通ります。プラグイン UI を同梱できる対応 MOD の一例として、[**Beatoraja-Song-Request**](https://github.com/brkDOTstl/Beatoraja-Song-Request)（`v1.1.0+`）があります。

### 開発・テスト・単体バイナリのビルド

```powershell
# 依存パッケージのインストール
npm install

# 開発サーバー起動 (Vite + Tauri)
npm run tauri dev

# フロントエンドの型チェック＆ビルド
npm run build

# Rust バックエンドの単体テスト実行
cargo test --manifest-path src-tauri/Cargo.toml

# 単体実行ファイル (src-tauri/target/release/raja-launcher.exe) のビルド
npx tauri build --no-bundle
```

### 同梱ランタイム付きポータブル版（`runtime/` 同梱）のビルド

BellSoft Liberica JRE 21 Full など **JavaFX を含む Full JRE** のパスを指定して `scripts/build-portable.ps1` を実行すると、`release-dist\RajaLauncher\` 配下に `RajaLauncher.exe` と `runtime/`（Java + ヘッドレス Everything）をまとめて生成します。

```powershell
.\scripts\build-portable.ps1 -RuntimeSource "C:\path\to\liberica-jre-21-full"
```

主なオプション:

| パラメータ | 説明 |
| --- | --- |
| `-RuntimeSource <path>` | 同梱する JavaFX 対応 JRE / JDK（例: BellSoft Liberica JRE 21 Full）のパス |
| `-EverythingSource <path>` | 同梱する `Everything.exe` のパス（未指定時は一般的なインストール先を自動検索） |
| `-DownloadEverything` | ポータブル版 Everything を自動ダウンロードして `runtime/everything/` へ配置 |
| `-UseJlink` | JDK 指定時に `jlink` で JavaFX 込みの軽量カスタム JRE を生成 |
| `-PortableFlag` | 出力フォルダに `portable.flag` を同梱してポータブルモードを既定化 |

---

## リポジトリ構成

```text
RajaLauncher/
├── src/                         # React + TypeScript + Tailwind CSS v4 フロントエンド
│   ├── views/                   # Play / Mods / IR / Skins / Settings / Library / PluginHost / Runtime / Logs
│   ├── components/              # 共通 UI、SkinPartPreview (Canvas)
│   ├── data/                    # 難易度表プリセット・解像度プリセット
│   └── i18n/                    # 日本語 / English / 简体中文 翻訳辞書
├── src-tauri/                   # Rust + Tauri v2 バックエンド
│   ├── src/                     # 起動制御、プラグイン UI ホスト (plugins.rs)、難易度表、DB/Everything、スキン解析、設定保護
│   ├── java-helpers/            # Java ヘルパーソース (SkinInspector / IrLoginProbe 等)
│   └── resources/               # 同梱済み raja-helpers.jar
├── PLUGIN_UI_SPEC.md            # JAR 同梱プラグイン UI 拡張仕様
└── scripts/
    └── build-portable.ps1       # runtime/ 同梱ポータブルビルドスクリプト
```

---

## 関連プロジェクト

- [**Beatoraja-Song-Request**](https://github.com/brkDOTstl/Beatoraja-Song-Request) — beatoraja / LR2oraja / Endless Dream 向けスタンドアロン配信リクエスト MOD（`songrequest.jar`）および Cloudflare Worker リレー

---

## ライセンス

[MIT License](./LICENSE)
