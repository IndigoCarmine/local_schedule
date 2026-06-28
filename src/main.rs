#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! local_schedule
//!
//! Windows タスクスケジューラ (schtasks) を薄くラップして、
//! `claude -p` を定期実行するジョブを GUI から登録・削除・即時実行・ログ確認できる簡易アプリ。
//!
//! 各タスクごとに:
//!   - prompts/<name>.txt   … claude に渡すプロンプト本文
//!   - runners/<name>.cmd   … `type prompt | claude -p >> log` を実行するランナー
//!   - logs/<name>.log      … 実行ログ（追記）
//! を生成し、schtasks /Create でスケジューラに登録する。
//! claude.exe は PATH 上にあるものを自動利用する（ランナー内で `claude` を直接呼ぶ）。

use eframe::egui;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[cfg(windows)]
use std::os::windows::process::CommandExt;
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// schtasks 上のタスク名に付ける接頭辞（フォルダ扱いになる）。
const TASK_PREFIX: &str = "local_schedule";

/// notifier.exe を探す。本体 exe と同じディレクトリに置かれている前提。
fn notifier_exe() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("notifier.exe")))
        .unwrap_or_else(|| PathBuf::from("notifier.exe"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum Schedule {
    /// 毎日 `time` に実行
    Daily,
    /// `interval` 時間ごとに実行
    Hourly,
    /// `interval` 分ごとに実行
    Minutes,
}

impl Schedule {
    fn label(&self) -> &'static str {
        match self {
            Schedule::Daily => "毎日（時刻指定）",
            Schedule::Hourly => "N 時間ごと",
            Schedule::Minutes => "N 分ごと",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Task {
    name: String,
    prompt: String,
    /// claude を実行する作業ディレクトリ（空なら %USERPROFILE%）
    workdir: String,
    schedule: Schedule,
    /// Daily のときの実行時刻 "HH:MM"
    time: String,
    /// Hourly / Minutes のときの間隔
    interval: u32,
    enabled: bool,
    /// 実行完了時に Windows トースト通知を出すか
    #[serde(default = "default_true")]
    notify: bool,
}

fn default_true() -> bool {
    true
}

impl Default for Task {
    fn default() -> Self {
        Task {
            name: "new_task".to_string(),
            prompt: "やりっぱなしの実験を labnote から探して、結果をまとめて報告して。".to_string(),
            workdir: String::new(),
            schedule: Schedule::Daily,
            time: "09:00".to_string(),
            interval: 1,
            enabled: true,
            notify: true,
        }
    }
}

/// アプリ全体のデータ保存先（%APPDATA%\local_schedule）。
struct Paths {
    #[allow(dead_code)]
    root: PathBuf,
    prompts: PathBuf,
    runners: PathBuf,
    logs: PathBuf,
    tasks_json: PathBuf,
}

impl Paths {
    fn new() -> Self {
        let root = dirs::data_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("local_schedule");
        let p = Paths {
            prompts: root.join("prompts"),
            runners: root.join("runners"),
            logs: root.join("logs"),
            tasks_json: root.join("tasks.json"),
            root,
        };
        let _ = fs::create_dir_all(&p.prompts);
        let _ = fs::create_dir_all(&p.runners);
        let _ = fs::create_dir_all(&p.logs);
        p
    }

    fn prompt_file(&self, name: &str) -> PathBuf {
        self.prompts.join(format!("{name}.txt"))
    }
    fn runner_file(&self, name: &str) -> PathBuf {
        self.runners.join(format!("{name}.cmd"))
    }
    fn launcher_file(&self, name: &str) -> PathBuf {
        self.runners.join(format!("{name}.vbs"))
    }
    fn log_file(&self, name: &str) -> PathBuf {
        self.logs.join(format!("{name}.log"))
    }
}

fn full_task_name(name: &str) -> String {
    format!("{TASK_PREFIX}\\{name}")
}

/// schtasks など外部コマンドをコンソール窓を出さずに実行し、(成功可否, stdout+stderr) を返す。
fn run_capture(program: &str, args: &[&str]) -> (bool, String) {
    let mut cmd = Command::new(program);
    cmd.args(args);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    match cmd.output() {
        Ok(out) => {
            let mut s = String::new();
            s.push_str(&String::from_utf8_lossy(&out.stdout));
            s.push_str(&String::from_utf8_lossy(&out.stderr));
            (out.status.success(), s.trim().to_string())
        }
        Err(e) => (false, format!("{program} の起動に失敗: {e}")),
    }
}

struct App {
    paths: Paths,
    tasks: Vec<Task>,
    selected: Option<usize>,
    status: String,
    /// 選択中タスクのログ表示用バッファ
    log_view: String,
    /// claude.exe の検出結果（起動時に1回）
    claude_path: String,
}

impl App {
    fn new() -> Self {
        let paths = Paths::new();
        let tasks = load_tasks(&paths.tasks_json);
        let claude_path = match run_capture("where", &["claude"]) {
            (true, out) if !out.is_empty() => out.lines().next().unwrap_or("").to_string(),
            _ => String::new(),
        };
        let selected = if tasks.is_empty() { None } else { Some(0) };
        let mut app = App {
            paths,
            tasks,
            selected,
            status: "準備完了".to_string(),
            log_view: String::new(),
            claude_path,
        };
        app.refresh_log_view();
        app
    }

    fn save(&mut self) {
        match serde_json::to_string_pretty(&self.tasks) {
            Ok(json) => {
                if let Err(e) = fs::write(&self.paths.tasks_json, json) {
                    self.status = format!("保存失敗: {e}");
                } else {
                    self.status = "保存しました".to_string();
                }
            }
            Err(e) => self.status = format!("シリアライズ失敗: {e}"),
        }
    }

    /// プロンプトファイルとランナー .cmd を生成する。
    fn write_runner(&self, task: &Task) -> std::io::Result<()> {
        let prompt_path = self.paths.prompt_file(&task.name);
        let log_path = self.paths.log_file(&task.name);
        fs::write(&prompt_path, &task.prompt)?;

        let workdir = if task.workdir.trim().is_empty() {
            "%USERPROFILE%".to_string()
        } else {
            task.workdir.clone()
        };

        // 1回分の出力を一時ファイルに取り、ログに追記しつつ通知本文として使う。
        let out_path = self.paths.logs.join(format!("{}.out.txt", task.name));

        // 完了時の通知行（notify が有効なときだけランナーに含める）。
        // 通知専用 exe を直接呼ぶ（PowerShell 非経由）。
        let notify_line = if task.notify {
            format!(
                "\"{notifier}\" --title \"{name} (exit %EC%)\" --body-file \"{out}\"\r\n",
                notifier = notifier_exe().display(),
                name = task.name,
                out = out_path.display(),
            )
        } else {
            String::new()
        };

        // claude は PATH から自動検出（ランナー内で `claude` を直接呼ぶ）。
        let cmd = format!(
            "@echo off\r\n\
             chcp 65001 >nul\r\n\
             cd /d \"{workdir}\"\r\n\
             echo ==== START %date% %time% ==== >> \"{log}\"\r\n\
             type \"{prompt}\" | claude -p --dangerously-skip-permissions > \"{out}\" 2>&1\r\n\
             set \"EC=%errorlevel%\"\r\n\
             type \"{out}\" >> \"{log}\"\r\n\
             echo ==== END   %date% %time% (exit %EC%) ==== >> \"{log}\"\r\n\
             echo. >> \"{log}\"\r\n\
             {notify}",
            workdir = workdir,
            log = log_path.display(),
            prompt = prompt_path.display(),
            out = out_path.display(),
            notify = notify_line,
        );
        fs::write(self.paths.runner_file(&task.name), cmd)?;

        // .vbs ラッパー：cmd 窓を出さずに .cmd を実行する（Run の第2引数 0 = 非表示）。
        let vbs = format!(
            "Set sh = CreateObject(\"WScript.Shell\")\r\n\
             sh.Run \"cmd /c \"\"\" & \"{cmd}\" & \"\"\"\", 0, True\r\n",
            cmd = self.paths.runner_file(&task.name).display(),
        );
        fs::write(self.paths.launcher_file(&task.name), vbs)?;
        Ok(())
    }

    /// schtasks /Create でスケジューラに登録（既存は /F で上書き）。
    fn register(&mut self, idx: usize) {
        let task = self.tasks[idx].clone();
        if task.name.trim().is_empty() {
            self.status = "タスク名が空です".to_string();
            return;
        }
        if let Err(e) = self.write_runner(&task) {
            self.status = format!("ランナー生成失敗: {e}");
            return;
        }
        // schtasks には .vbs ラッパーを登録（cmd 窓が出ない）。
        let runner = self.paths.launcher_file(&task.name);
        let runner_quoted = format!("wscript \"{}\"", runner.display());
        let tn = full_task_name(&task.name);

        let mut args: Vec<String> = vec![
            "/Create".into(),
            "/TN".into(),
            tn.clone(),
            "/TR".into(),
            runner_quoted,
            "/F".into(),
            "/RL".into(),
            "LIMITED".into(),
        ];
        match task.schedule {
            Schedule::Daily => {
                args.push("/SC".into());
                args.push("DAILY".into());
                args.push("/ST".into());
                args.push(task.time.clone());
            }
            Schedule::Hourly => {
                args.push("/SC".into());
                args.push("HOURLY".into());
                args.push("/MO".into());
                args.push(task.interval.max(1).to_string());
            }
            Schedule::Minutes => {
                args.push("/SC".into());
                args.push("MINUTE".into());
                args.push("/MO".into());
                args.push(task.interval.max(1).to_string());
            }
        }
        let arg_refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
        let (ok, out) = run_capture("schtasks", &arg_refs);
        if ok {
            self.status = format!("登録成功: {tn}");
            // 無効化指定なら登録直後に止める
            if !task.enabled {
                let _ = run_capture("schtasks", &["/Change", "/TN", &tn, "/DISABLE"]);
            }
        } else {
            self.status = format!("登録失敗: {out}");
        }
    }

    fn unregister(&mut self, name: &str) {
        let tn = full_task_name(name);
        let (ok, out) = run_capture("schtasks", &["/Delete", "/TN", &tn, "/F"]);
        self.status = if ok {
            format!("スケジューラから削除: {tn}")
        } else {
            format!("削除失敗: {out}")
        };
    }

    fn run_now(&mut self, idx: usize) {
        let task = self.tasks[idx].clone();
        // 登録済みなら schtasks /Run、未登録ならランナーを直接起動
        if let Err(e) = self.write_runner(&task) {
            self.status = format!("ランナー生成失敗: {e}");
            return;
        }
        let tn = full_task_name(&task.name);
        let (ok, _) = run_capture("schtasks", &["/Run", "/TN", &tn]);
        if ok {
            self.status = format!("実行開始（スケジューラ経由）: {}", task.name);
        } else {
            // 未登録時は .vbs ラッパー経由で起動（cmd 窓なし）
            let launcher = self.paths.launcher_file(&task.name);
            let mut c = Command::new("wscript");
            c.arg(launcher.display().to_string());
            #[cfg(windows)]
            c.creation_flags(CREATE_NO_WINDOW);
            match c.spawn() {
                Ok(_) => self.status = format!("実行開始（直接）: {}", task.name),
                Err(e) => self.status = format!("実行失敗: {e}"),
            }
        }
    }

    fn query_status(&mut self, name: &str) {
        let tn = full_task_name(name);
        let (_ok, out) = run_capture(
            "schtasks",
            &["/Query", "/TN", &tn, "/FO", "LIST", "/V"],
        );
        self.status = if out.is_empty() {
            "未登録、または取得できませんでした".to_string()
        } else {
            // 主要行だけ拾う
            let mut picked = Vec::new();
            for line in out.lines() {
                let l = line.trim();
                if l.starts_with("Status")
                    || l.starts_with("状態")
                    || l.starts_with("Next Run Time")
                    || l.starts_with("次回")
                    || l.starts_with("Last Run Time")
                    || l.starts_with("前回")
                    || l.starts_with("Last Result")
                {
                    picked.push(l.to_string());
                }
            }
            if picked.is_empty() {
                "登録済み（詳細は取得できませんでした）".to_string()
            } else {
                picked.join(" / ")
            }
        };
    }

    fn refresh_log_view(&mut self) {
        self.log_view.clear();
        if let Some(idx) = self.selected {
            if let Some(task) = self.tasks.get(idx) {
                let log = self.paths.log_file(&task.name);
                if let Ok(content) = fs::read_to_string(&log) {
                    // 末尾 8000 文字程度だけ表示
                    let start = content.len().saturating_sub(8000);
                    self.log_view = content[start..].to_string();
                } else {
                    self.log_view = "(ログはまだありません)".to_string();
                }
            }
        }
    }

    /// 通知が正しく出るか確認するためのテストトーストを表示する。
    fn test_notify(&mut self, name: &str) {
        let notifier = notifier_exe();
        if !notifier.exists() {
            self.status = format!(
                "notifier.exe が見つかりません（{}）。`cargo build --release` で両方ビルドしてください。",
                notifier.display()
            );
            return;
        }
        let (ok, out) = run_capture(
            &notifier.display().to_string(),
            &[
                "--title",
                &format!("{name}（通知テスト）"),
                "--body",
                "これはテスト通知です。実行が完了すると結果がここに表示されます。",
            ],
        );
        self.status = if ok {
            "通知テストを送信しました（画面右下を確認）".to_string()
        } else {
            format!("通知テスト失敗: {out}")
        };
    }

    fn open_log_external(&mut self) {
        if let Some(idx) = self.selected {
            let log = self.paths.log_file(&self.tasks[idx].name);
            if !log.exists() {
                let _ = fs::write(&log, "");
            }
            let _ = Command::new("notepad")
                .arg(log.display().to_string())
                .spawn();
        }
    }
}

fn load_tasks(path: &Path) -> Vec<Task> {
    match fs::read_to_string(path) {
        Ok(s) => serde_json::from_str(&s).unwrap_or_default(),
        Err(_) => Vec::new(),
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // ===== 左: タスク一覧 =====
        egui::SidePanel::left("list")
            .resizable(true)
            .default_width(220.0)
            .show(ctx, |ui| {
                ui.heading("タスク");
                ui.separator();
                if ui.button("＋ 新規タスク").clicked() {
                    self.tasks.push(Task::default());
                    self.selected = Some(self.tasks.len() - 1);
                    self.refresh_log_view();
                }
                ui.separator();
                egui::ScrollArea::vertical().show(ui, |ui| {
                    let mut clicked = None;
                    for (i, t) in self.tasks.iter().enumerate() {
                        let mark = if t.enabled { "●" } else { "○" };
                        let label = format!("{mark} {}", t.name);
                        if ui
                            .selectable_label(self.selected == Some(i), label)
                            .clicked()
                        {
                            clicked = Some(i);
                        }
                    }
                    if let Some(i) = clicked {
                        self.selected = Some(i);
                        self.refresh_log_view();
                    }
                });
            });

        // ===== 下: ステータスバー =====
        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label("状態:");
                ui.label(&self.status);
            });
            ui.horizontal(|ui| {
                ui.label("claude.exe:");
                if self.claude_path.is_empty() {
                    ui.colored_label(egui::Color32::from_rgb(220, 80, 80), "PATH 上に見つかりません");
                } else {
                    ui.label(&self.claude_path);
                }
            });
        });

        // ===== 中央: 詳細・編集 =====
        egui::CentralPanel::default().show(ctx, |ui| {
            let Some(idx) = self.selected else {
                ui.centered_and_justified(|ui| {
                    ui.label("左の「＋ 新規タスク」から作成してください");
                });
                return;
            };

            // 操作ボタン群（task の借用を避けるためフラグで受ける）
            let mut do_register = false;
            let mut do_unregister = false;
            let mut do_run = false;
            let mut do_status = false;
            let mut do_delete = false;
            let mut do_open_log = false;
            let mut do_save = false;
            let mut do_test_notify = false;

            {
                let task = &mut self.tasks[idx];
                egui::Grid::new("form")
                    .num_columns(2)
                    .spacing([12.0, 8.0])
                    .show(ui, |ui| {
                        ui.label("タスク名");
                        ui.text_edit_singleline(&mut task.name);
                        ui.end_row();

                        ui.label("有効");
                        ui.checkbox(&mut task.enabled, "スケジュール有効");
                        ui.end_row();

                        ui.label("通知");
                        ui.checkbox(&mut task.notify, "完了時に Windows トースト通知を出す");
                        ui.end_row();

                        ui.label("スケジュール");
                        egui::ComboBox::from_id_source("sched")
                            .selected_text(task.schedule.label())
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut task.schedule, Schedule::Daily, Schedule::Daily.label());
                                ui.selectable_value(&mut task.schedule, Schedule::Hourly, Schedule::Hourly.label());
                                ui.selectable_value(&mut task.schedule, Schedule::Minutes, Schedule::Minutes.label());
                            });
                        ui.end_row();

                        match task.schedule {
                            Schedule::Daily => {
                                ui.label("実行時刻 (HH:MM)");
                                ui.text_edit_singleline(&mut task.time);
                                ui.end_row();
                            }
                            Schedule::Hourly => {
                                ui.label("間隔（時間）");
                                ui.add(egui::DragValue::new(&mut task.interval).clamp_range(1..=24));
                                ui.end_row();
                            }
                            Schedule::Minutes => {
                                ui.label("間隔（分）");
                                ui.add(egui::DragValue::new(&mut task.interval).clamp_range(1..=1440));
                                ui.end_row();
                            }
                        }

                        ui.label("作業ディレクトリ");
                        ui.text_edit_singleline(&mut task.workdir);
                        ui.end_row();
                    });

                ui.add_space(6.0);
                ui.label("プロンプト（claude -p に標準入力で渡されます）");
                egui::ScrollArea::vertical()
                    .id_source("prompt_scroll")
                    .max_height(140.0)
                    .show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::multiline(&mut task.prompt)
                                .desired_width(f32::INFINITY)
                                .desired_rows(6),
                        );
                    });
            }

            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                if ui.button("💾 保存").clicked() {
                    do_save = true;
                }
                if ui.button("⬆ スケジューラへ登録/更新").clicked() {
                    do_register = true;
                }
                if ui.button("▶ 今すぐ実行").clicked() {
                    do_run = true;
                }
                if ui.button("📋 状態を確認").clicked() {
                    do_status = true;
                }
                if ui.button("🗑 スケジューラから解除").clicked() {
                    do_unregister = true;
                }
                if ui.button("📰 ログを開く").clicked() {
                    do_open_log = true;
                }
                if ui.button("🔔 通知テスト").clicked() {
                    do_test_notify = true;
                }
                if ui.button("🔄 ログ再読込").clicked() {
                    do_status = false;
                    self.refresh_log_view();
                }
                ui.separator();
                if ui.button("❌ このタスクを削除").clicked() {
                    do_delete = true;
                }
            });

            ui.separator();
            ui.label("最新ログ（末尾）");
            egui::ScrollArea::vertical()
                .id_source("log_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::multiline(&mut self.log_view.as_str())
                            .desired_width(f32::INFINITY)
                            .font(egui::TextStyle::Monospace),
                    );
                });

            // ---- ボタン処理 ----
            let name = self.tasks[idx].name.clone();
            if do_save {
                self.save();
            }
            if do_register {
                self.save();
                self.register(idx);
            }
            if do_run {
                self.run_now(idx);
            }
            if do_status {
                self.query_status(&name);
            }
            if do_unregister {
                self.unregister(&name);
            }
            if do_open_log {
                self.open_log_external();
            }
            if do_test_notify {
                self.test_notify(&name);
            }
            if do_delete {
                // スケジューラからも解除してから一覧から除去
                self.unregister(&name);
                self.tasks.remove(idx);
                self.selected = if self.tasks.is_empty() {
                    None
                } else {
                    Some(idx.saturating_sub(1))
                };
                self.save();
                self.refresh_log_view();
            }
        });
    }
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([880.0, 660.0])
            .with_title("local_schedule — claude -p ジョブ管理"),
        ..Default::default()
    };
    eframe::run_native(
        "local_schedule",
        options,
        Box::new(|cc| {
            // 日本語表示のためのフォント設定
            install_japanese_font(&cc.egui_ctx);
            Ok(Box::new(App::new()))
        }),
    )
}

/// Windows 同梱の游ゴシック等を読み込んで日本語を表示できるようにする。
fn install_japanese_font(ctx: &egui::Context) {
    let candidates = [
        r"C:\Windows\Fonts\YuGothM.ttc",
        r"C:\Windows\Fonts\meiryo.ttc",
        r"C:\Windows\Fonts\msgothic.ttc",
        r"C:\Windows\Fonts\YuGothR.ttc",
    ];
    for path in candidates {
        if let Ok(bytes) = fs::read(path) {
            let mut fonts = egui::FontDefinitions::default();
            fonts
                .font_data
                .insert("jp".to_owned(), egui::FontData::from_owned(bytes));
            fonts
                .families
                .entry(egui::FontFamily::Proportional)
                .or_default()
                .insert(0, "jp".to_owned());
            fonts
                .families
                .entry(egui::FontFamily::Monospace)
                .or_default()
                .push("jp".to_owned());
            ctx.set_fonts(fonts);
            return;
        }
    }
}
