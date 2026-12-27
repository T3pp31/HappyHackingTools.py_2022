# HappyHackingTools

CTF Solver Workbench として使える、CTF解法支援デスクトップアプリです。
Local-first CTF Assistant として、問題文・入力文字列・配布ファイル・解析メモを手元で扱いながら、flag 候補の発見と writeup 作成までを支援することを目指しています。

A local-first CTF solver workbench built with Rust + Tauri v2 and a React/TypeScript frontend, designed to help organize CTF workspaces, transform challenge strings, inspect artifacts, detect flag candidates, and export writeups.

## インストール

### Windows 利用者向け

GitHub Releases に添付される `HappyHackingTools-bootstrapper.exe` の利用を推奨します。  
bootstrapper は Windows 用インストーラーを取得して起動します。

- Npcap は初回必須ではありません
- ARP Spoof など Npcap 依存機能を開く時にアプリ内でダウンロード導線を案内します
- 上級者向けには Tauri が生成する Windows インストーラーも併せて配布します

### 開発者・Contributor 向け

開発環境のセットアップ手順は [CONTRIBUTING.md](./CONTRIBUTING.md) を参照してください。

## 注意事項 / Disclaimer

ペネトレーション・CTF目的に作成しているので、第三者に対する攻撃に使用しないようにしてください。
本レポジトリ所有者はいかなる責任も負いません。

This tool is designed for penetration testing and CTF purposes only, and must not be used for attacks against third parties.
The owner of this repository assumes no responsibility whatsoever.

## 技術スタック

| カテゴリ | 技術 |
|---------|------|
| バックエンド | Rust (Edition 2021, MSRV 1.77.2) |
| フレームワーク | Tauri v2 |
| フロントエンド | React 18 + TypeScript 5.6 |
| ビルドツール | Vite 5 |
| ルーティング | React Router v7 |
| テスト | Vitest + Testing Library + happy-dom / node:test |
| パケットキャプチャ | pnet / pcap (Npcap SDK) |
| 設定管理 | TOML |

## 機能一覧

### CTF 解法支援の主機能

| 機能 | 説明 |
|------|------|
| CTF Workspace | 問題ごとのメモ、入力、成果物、解析状況をまとめる作業スペース |
| CTF Reference | CTFでよく使う調査観点、コマンド、解析の初動メモ |
| Artifact Analyzer | 配布ファイルのバイナリ表示、文字列抽出、メタ情報確認などの初動解析 |
| Flag Candidate Detection | 解析結果や入力テキストから flag 形式らしい候補を抽出・整理 |
| Writeup Export | 解法メモ、コマンド履歴、発見した flag 候補を writeup として出力 |
| AI Assistant (CTF Agent) | OpenAI 互換 API を使って、Workspace コンテキストから変換候補・次の調査手順・flag 候補の解釈を日本語で提案 |

### Advanced / Network Lab / Legacy・Experimental

以下はネットワーク検証や学習用の補助機能です。CTF 解法ワークフローの中心機能ではなく、必要な環境・権限・Npcap 依存を確認したうえで使用します。

| 機能 | 説明 |
|------|------|
| LAN スキャン | ARP を使用したローカルネットワーク内のホスト検出、ベンダー情報の取得 |
| ポートスキャン | 指定ホストのオープンポート検出 |
| ARP スプーフィング | ARP テーブルのポイズニングとパケットスニッフィング |
| Web Check | Web 問題や検証対象の基本チェック補助 |
| ネットワーク情報 | ネットワークインターフェース情報の表示 |

## ディレクトリ構成

```
HappyHackingTools.py_2022/
├── src/                          # フロントエンド (React/TypeScript)
│   ├── components/               # 共通 UI コンポーネント
│   │   ├── Layout/
│   │   ├── common/
│   │   └── ctf/                  # CTF AI Assistant パネル等
│   ├── features/
│   │   └── ctf/                  # CTF 解法ロジック (変換・検出・Writeup・AI連携等)
│   ├── pages/                    # ページコンポーネント
│   ├── config/                   # フロントエンド設定 (defaults.ts)
│   ├── hooks/                    # カスタム React フック
│   ├── types/                    # TypeScript 型定義
│   └── styles/                   # スタイルシート
├── src-tauri/                    # バックエンド (Rust/Tauri)
│   ├── src/
│   │   ├── agent/                # OpenAI 互換 LLM クライアント・API キー安全保存
│   │   ├── commands/             # Tauri コマンド (IPC ハンドラ)
│   │   ├── network/              # ネットワーク処理モジュール
│   │   ├── utils/                # ユーティリティ (バイナリ処理等)
│   │   ├── config.rs             # アプリケーション設定
│   │   ├── error.rs              # エラー型定義
│   │   ├── lib.rs                # Tauri アプリケーション初期化
│   │   └── main.rs               # エントリポイント
│   ├── config/
│   │   └── default.toml          # デフォルト設定ファイル
│   ├── capabilities/             # Tauri v2 権限設定
│   └── tauri.conf.json           # Tauri 設定
├── tools/
│   └── windows-bootstrapper/     # Windows 向けインストーラー取得・起動ツール
├── tests/                        # Vitest / node:test / 補助検証テスト
├── docs/                         # 補足ドキュメント
├── scripts/                      # ビルドスクリプト
│   └── setup-npcap-sdk.ps1       # Npcap SDK セットアップ
├── package.json
├── vite.config.ts
├── vitest.config.ts
└── tsconfig.json
```

## 動作環境

### 開発時の要件

- **Node.js** 22.13.0 以上 (npm が利用可能であること)
- **Rust** (Edition 2021, MSRV 1.77.2 以上)
- **Npcap** (Windows でパケットキャプチャ機能を使用する場合)
  - Npcap 本体: https://npcap.com/#download
  - Npcap SDK: ビルド時に必要

Windows 版は `wpcap.dll` / `Packet.dll` を遅延ロードするため、Npcap ランタイムが未導入でもアプリ起動自体は可能です。Npcap 依存機能ではダウンロード導線を案内します。

### Npcap SDK のセットアップ (Windows)

Npcap SDK は以下のいずれかの方法で配置してください。

1. 環境変数 `NPCAP_SDK_DIR` に SDK ルートディレクトリを設定する
2. 以下のいずれかのパスに配置する:
   - `C:\npcap-sdk\Lib\x64`
   - `C:\Program Files\Npcap SDK\Lib\x64`
   - `%USERPROFILE%\.npcap-sdk\Lib\x64`

または、付属のセットアップスクリプトを使用できます:

```powershell
.\scripts\setup-npcap-sdk.ps1
```

### 対応 OS

- Windows (アプリ起動は可能。ARP Spoof などの Npcap 依存機能には Npcap が必要)
- Linux / macOS (libpcap が必要)

## 開発

`npm ci`、`npx tauri dev`、`npx tauri build` などの開発者向け手順は [CONTRIBUTING.md](./CONTRIBUTING.md) に集約しています。  
ビルド成果物は `src-tauri/target/release/` に出力されます。

## 開発コマンド

| コマンド | 説明 |
|---------|------|
| `npm run dev` | Vite 開発サーバーのみ起動 (フロントエンド単体) |
| `npx tauri dev` | Tauri 開発モード (フロントエンド + バックエンド) |
| `npx tauri build` | リリースビルド |
| `npm run build` | フロントエンドのみビルド |
| `npm run lint` | ESLint によるコード検査 |
| `npm test` | Vitest テスト実行 |
| `npm run test:consistency` | `tests/*.test.mjs` の node:test 整合性チェック |
| `npx vitest --coverage` | カバレッジ付きテスト実行 |
| `node --test tests/buildRsConsistency.test.mjs` | `build.rs` の構造検証 |
| `node --test tests/readmeConsistency.test.mjs` | README 整合性チェック |
| `node --test tests/buildDelayLoadConsistency.test.mjs` | 遅延ロード設定の回帰チェック |
| `node --test tests/ciWorkflowConsistency.test.mjs` | CI workflow / Contributor 文書の整合性チェック |
| `node --test tests/releaseWorkflowConsistency.test.mjs` | Release / Contributor 文書の整合性チェック |
| `node --test tests/repoCleanupConsistency.test.mjs` | 不要生成物・旧資産の再混入防止チェック |
| `node --test tests/tauriVersionConsistency.test.mjs` | Tauri npm/Rust 依存バージョン整合チェック |
| `cargo check --manifest-path src-tauri/Cargo.toml` | Rust/Tauri バックエンドの型・依存関係チェック |
| `cargo test --manifest-path src-tauri/Cargo.toml` | Rust/Tauri バックエンドの単体テスト |
| `cargo test --manifest-path tools/windows-bootstrapper/Cargo.toml` | Windows bootstrapper の単体テスト |

## 設定

アプリケーションの設定は `src-tauri/config/default.toml` で管理されています。

| セクション | 設定項目 | 説明 |
|-----------|---------|------|
| `[scan]` | `arp_timeout_ms` | ARP 応答タイムアウト (ms) |
| `[scan]` | `arp_retry_count` | ARP リトライ回数 |
| `[scan]` | `port_scan_timeout_ms` | ポートスキャンタイムアウト (ms) |
| `[scan]` | `port_scan_concurrency` | ポートスキャン同時接続数 |
| `[scan]` | `sniff_timeout_sec` | スニッフィングタイムアウト (秒) |
| `[scan]` | `poison_interval_sec` | ARP ポイズニング間隔 (秒) |
| `[scan]` | `reset_packet_count` | ARP 停止時に送信する復旧パケット数 |
| `[scan]` | `progress_report_interval` | 進捗イベント送信間隔 |
| `[scan]` | `lan_scan_arp_retry_count` | LAN スキャン時の ARP リトライ回数 |
| `[scan]` | `lan_scan_concurrency` | LAN スキャン同時実行数 |
| `[vendor]` | `api_url` | MAC ベンダー API の URL |
| `[vendor]` | `use_local_oui` | ローカル OUI データベースの使用 |
| `[vendor]` | `api_timeout_ms` | MAC ベンダー API タイムアウト (ms) |
| `[vendor]` | `user_agent` | MAC ベンダー API 呼び出し時の User-Agent |
| `[network]` | `udp_probe_target` | ネットワーク情報取得時の UDP プローブ先 |
| `[network]` | `enable_external_cli_fallback` | `netsh` / `ip` フォールバックの有効化 |
| `[feature_flags]` | `prefer_rust_implementation` | Rust 実装を優先するか |
| `[paths]` | `pcap_output_dir` | キャプチャファイル出力先 |
| `[paths]` | `pcap_filename` | キャプチャファイル名 |
| `[binary]` | `max_read_bytes` | バイナリ解析時の最大読み込みバイト数 |
| `[binary]` | `hex_dump_bytes` | 16 進ダンプ表示の最大バイト数 |
| `[binary]` | `decoded_text_max_chars` | デコード文字列表示の最大文字数 |
| `[binary]` | `max_strings` | 抽出する文字列の最大件数 |
| `[binary]` | `min_string_len` | 抽出対象とする最小文字列長 |
| `[binary]` | `magic_bytes_len` | 先頭マジックバイトの取得長 |
| `[binary]` | `max_flag_candidates` | 抽出する flag 候補の最大件数 |
| `[agent]` | `default_base_url` | AI Assistant の既定 Provider Endpoint (Base URL) |
| `[agent]` | `default_model` | AI Assistant の既定モデル名 |
| `[agent]` | `timeout_ms` | LLM API リクエストのタイムアウト (ms) |
| `[agent]` | `max_context_chars` | LLM へ送信する CTF コンテキストの最大文字数 |

## AI Assistant (CTF Agent) 設定

CTF Workspace (`/ctf`) 内の **AI Assistant (CTF Agent)** パネルから、OpenAI 互換の Chat Completions API を利用できます。

1. **設定の登録・更新・削除**
   - `Provider Endpoint (Base URL)`: 既定は `https://api.openai.com/v1`。Base URL を変更することで OpenAI 互換プロバイダーやローカル LLM（例: Ollama `http://localhost:11434/v1`）も利用できます。リモート接続先は `https://` のみ許可し、`http://` はループバック (`localhost` / `127.0.0.1` / `::1`) に限定されます。
   - `Model`: 利用するモデル名（例: `gpt-4o-mini`、`llama3.1` など）。
   - `API Key`: パネルから登録・更新・削除できます（`localhost` / `127.0.0.1` のローカル LLM の場合は空欄でも利用可能です）。接続先オリジンを変更して新しい API キーを入力せずに保存した場合は、別プロバイダーへの誤送信を防ぐため既存の API キーを自動削除します。
2. **API キーの安全な保存**
   - API キーは OS の資格情報ストア（macOS Keychain / Windows Credential Manager / Linux Secret Service）への保存を優先します。
   - OS Keyring が利用できない環境では、API キーをディスクへ書き出さず**アプリ起動中のメモリ上のみに一時保持**します（この環境ではアプリ再起動後に API キーの再入力が必要です）。
   - API キーの生値は画面・ログ・リポジトリ・PR へ出力しません（画面上はマスク済みヒントのみ表示）。
3. **利用範囲と外部送信に関する注意**
   - AI Assistant は Workspace メモ・解析対象テキスト・自動検出候補・操作履歴をもとにした**分析・変換候補の提案・次の調査手順・flag 候補の解釈・writeup 記録支援**のみを行います。
   - **リモート LLM 利用時の注意**: 外部プロバイダーを設定して「AIに相談」を実行すると、Challenge 名・Workspace メモ・入力テキスト・直近の変換結果・検出候補・操作履歴・直近の会話履歴が外部プロバイダーへ送信されます。秘密鍵や個人情報などの機密データを含めないようにしてください（完全ローカルで完結させたい場合はローカル LLM を利用してください）。
   - ネットワーク攻撃や ARP Spoof 等の攻撃処理を AI が自動実行する機能は含まれません。

## セキュリティ設定変更後の確認手順

`src-tauri/tauri.conf.json` と `src-tauri/capabilities/default.json` の権限を絞った後は、以下の手順で必要機能だけが動作することを確認してください。

1. アプリを起動する。
   ```bash
   npx tauri dev
   ```
2. Npcap が未インストールの環境で LAN Scan / ARP Spoof など Npcap 依存機能を開く。
3. Npcap 案内ダイアログに表示される `https://npcap.com/#download` のリンクをクリックし、既定ブラウザで外部ページが開くことを確認する。
4. バイナリビューアで「Select File」を実行し、ファイル選択ダイアログが開くことと、選択ファイルの読み取りが成功することを確認する。
5. 上記以外の画面操作で、外部 URL を任意に開く導線が存在しないことを確認する。
6. 開発者ツールの Console に CSP 違反エラーが継続的に出ていないことを確認する。

補足:
- 現在の権限は `core:default`、`dialog:allow-open`、`dialog:allow-save`、`shell:allow-open` のみを許可し、`fs:default` など広い権限は付与しない構成です。
- 外部リンク導線は Npcap ダイアログに限定し、`shell.open` は `https://npcap.com/#download` のみ許可する設定です。
