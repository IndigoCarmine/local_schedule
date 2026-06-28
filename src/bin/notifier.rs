#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! notifier — 通知専用の極小 egui ポップアップ。
//! Markdown をレンダリングして表示する。手動で閉じるまで消えない。
//!
//! 使い方:
//!   notifier --title "タイトル" --body "**Markdown** 本文"
//!   notifier --title "タイトル" --body-file "C:\path\to\result.txt"

use eframe::egui;
use egui_commonmark::{CommonMarkCache, CommonMarkViewer};
use std::fs;

struct Notifier {
    title: String,
    body: String,
    cache: CommonMarkCache,
}

impl eframe::App for Notifier {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.add_space(4.0);
            ui.heading(&self.title);
            ui.separator();
            egui::ScrollArea::vertical()
                .max_height(f32::INFINITY)
                .show(ui, |ui| {
                    CommonMarkViewer::new().show(ui, &mut self.cache, &self.body);
                });
            ui.separator();
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("  閉じる  ").clicked() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
        });
    }
}

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().collect();

    let mut title = String::from("local_schedule");
    let mut body = String::new();

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--title" => {
                if let Some(v) = args.get(i + 1) {
                    title = v.clone();
                }
                i += 2;
            }
            "--body" => {
                if let Some(v) = args.get(i + 1) {
                    body = v.clone();
                }
                i += 2;
            }
            "--body-file" => {
                if let Some(v) = args.get(i + 1) {
                    body = fs::read_to_string(v).unwrap_or_default();
                }
                i += 2;
            }
            _ => i += 1,
        }
    }

    let body = if body.trim().is_empty() {
        "(出力なし)".to_string()
    } else {
        body
    };

    let (screen_w, screen_h) = get_screen_size();
    let win_w = 480.0_f32;
    let win_h = 360.0_f32;
    let pos_x = (screen_w as f32 - win_w - 16.0).max(0.0);
    let pos_y = (screen_h as f32 - win_h - 48.0).max(0.0);

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([win_w, win_h])
            .with_position([pos_x, pos_y])
            .with_title("local_schedule 通知")
            .with_always_on_top()
            .with_resizable(true),
        ..Default::default()
    };

    eframe::run_native(
        "notifier",
        options,
        Box::new(|cc| {
            install_japanese_font(&cc.egui_ctx);
            Ok(Box::new(Notifier {
                title,
                body,
                cache: CommonMarkCache::default(),
            }))
        }),
    )
}

fn get_screen_size() -> (i32, i32) {
    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};
        unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) }
    }
    #[cfg(not(target_os = "windows"))]
    {
        (1920, 1080)
    }
}

fn install_japanese_font(ctx: &egui::Context) {
    let candidates = [
        r"C:\Windows\Fonts\YuGothM.ttc",
        r"C:\Windows\Fonts\meiryo.ttc",
        r"C:\Windows\Fonts\msgothic.ttc",
    ];
    for path in candidates {
        if let Ok(bytes) = std::fs::read(path) {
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
