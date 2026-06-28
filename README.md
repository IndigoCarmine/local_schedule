# local_schedule

Claude Codeに雑に作らせただけなので、機能は保証しません！

Windows タスクスケジューラ (`schtasks`) を薄くラップして、
`claude -p` を定期実行するジョブを **ネイティブ GUI (egui)** から管理する簡易アプリ。

Cowork のスケジュールタスクは Anthropic クラウドから接続するため LAN 内の MCP
(`http://mcp.local:9004` など) に届きません。一方 Claude Code CLI はローカルで動き、
すでに labnote 等に接続済みです。本アプリは **「ホスト側で `claude -p` をスケジュール実行する」**
方式（前述の回避策④）を GUI 化したものです。

## できること

- タスクの登録・削除
- Windows タスクスケジューラへの登録 / 更新 / 解除
- 手動（今すぐ）実行
- スケジュール変更（毎日 / N 時間ごと / N 分ごと）
- 実行ログの確認（アプリ内表示 + メモ帳で開く）
- **実行完了時に Windows トースト通知**（結果の末尾を表示、タスクごとに ON/OFF）
- `claude.exe` は PATH 上のものを自動検出

## 2つの実行ファイル

| exe | 役割 |
|---|---|
| `local_schedule.exe` | GUI 本体（タスク管理・スケジューラ連携） |
| `notifier.exe` | 通知専用の極小 exe。WinRT トーストを1つ出すだけ |

`notifier.exe` は本体と**同じフォルダ**に置いてください（本体・ランナーがそこを探します）。
PowerShell を一切経由しないため、実行ポリシーや pwsh / powershell.exe の差異の影響を受けません。

## 動作の仕組み

タスクごとに `%APPDATA%\local_schedule\` 配下へ生成します:

```
prompts\<name>.txt   … claude に渡すプロンプト本文
runners\<name>.cmd   … type prompt | claude -p >> log を実行
logs\<name>.log      … 実行ログ（追記）
tasks.json           … タスク定義
```

ランナーの中身（概略）:

```bat
cd /d "<作業ディレクトリ>"
type "prompts\<name>.txt" | claude -p > "logs\<name>.out.txt" 2>&1
set "EC=%errorlevel%"
type "logs\<name>.out.txt" >> "logs\<name>.log"
"notifier.exe" --title "<name> (exit %EC%)" --body-file "logs\<name>.out.txt"
```

これを `schtasks /Create /TN local_schedule\<name> /TR "<runner.cmd>" /SC DAILY /ST 09:00 /F`
でスケジューラに登録します。

## ビルド

[Rust ツールチェイン](https://rustup.rs/) が必要です。

```powershell
cd C:\path\to\local_schedule
cargo build --release
```

生成物: `target\release\local_schedule.exe`

そのまま `cargo run --release` でも起動できます。

## 注意

- `claude.exe` が PATH に無いとランナーが失敗します。下部バーで検出状況を確認できます。
- スケジューラ登録時、ログオンしていない時間帯にも走らせたい場合は、生成されたタスクの
  プロパティ（タスクスケジューラ GUI）で「ユーザーがログオンしているかどうかにかかわらず実行」
  に変更してください。本アプリは既定（ログオン時のみ・最小権限）で登録します。
- プロンプトは標準入力で `claude -p` に渡すため、引用符のエスケープを気にせず自由に書けます。
