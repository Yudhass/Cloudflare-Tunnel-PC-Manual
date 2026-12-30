#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eframe::egui;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const CLOUDFLARED_DOWNLOAD_URL: &str =
    "https://github.com/cloudflare/cloudflared/releases/latest/download/cloudflared-windows-amd64.exe";
const MAX_LOG_LINES: usize = 300;
const UI_ROUNDING: f32 = 4.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum TunnelMode {
    Quick,
    NamedToken,
}

impl Default for TunnelMode {
    fn default() -> Self {
        Self::Quick
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct AppConfig {
    mode: TunnelMode,
    local_url: String,
    token: String,
    custom_domain: String,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            mode: TunnelMode::Quick,
            local_url: "http://127.0.0.1:8000".to_string(),
            token: String::new(),
            custom_domain: String::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TunnelStatus {
    Offline,
    Connecting,
    Online,
    Error,
}

enum AppEvent {
    Log(String),
    DownloadProgress { downloaded: u64, total: Option<u64> },
    DownloadFinished(Result<PathBuf, String>),
}

struct CfTunnelApp {
    config: AppConfig,
    status: TunnelStatus,
    child: Option<Child>,
    cloudflared_path: Option<PathBuf>,
    active_url: Option<String>,
    logs: VecDeque<String>,
    tx: Sender<AppEvent>,
    rx: Receiver<AppEvent>,
    show_token: bool,
    auto_scroll: bool,
    downloading: bool,
    download_progress: (u64, Option<u64>),
    last_error: Option<String>,
    config_dirty: bool,
    connected_since: Option<Instant>,
    status_toast: Option<(String, Instant)>,
}

impl CfTunnelApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        apply_theme(&cc.egui_ctx);

        let (tx, rx) = mpsc::channel();
        let config = load_config();
        let cloudflared_path = find_cloudflared();

        let mut logs = VecDeque::new();
        logs.push_back("Aplikasi siap. Tunnel dalam keadaan MATI (OFFLINE).".to_string());
        if let Some(ref p) = cloudflared_path {
            logs.push_back(format!("cloudflared ditemukan: {}", p.display()));
        } else {
            logs.push_back(
                "cloudflared.exe belum ditemukan. Klik tombol 'Download cloudflared.exe' di atas."
                    .to_string(),
            );
        }

        Self {
            config,
            status: TunnelStatus::Offline,
            child: None,
            cloudflared_path,
            active_url: None,
            logs,
            tx,
            rx,
            show_token: false,
            auto_scroll: true,
            downloading: false,
            download_progress: (0, None),
            last_error: None,
            config_dirty: false,
            connected_since: None,
            status_toast: None,
        }
    }

    fn push_log(&mut self, line: String) {
        if self.logs.len() >= MAX_LOG_LINES {
            self.logs.pop_front();
        }
        self.logs.push_back(line);
    }

    fn show_toast(&mut self, msg: impl Into<String>) {
        self.status_toast = Some((msg.into(), Instant::now()));
    }

    fn start_download(&mut self) {
        if self.downloading {
            return;
        }
        self.downloading = true;
        self.download_progress = (0, None);
        self.last_error = None;
        self.push_log("Memulai unduhan cloudflared-windows-amd64.exe dari GitHub...".to_string());

        let tx = self.tx.clone();
        thread::spawn(move || {
            let target_dir = app_local_data_dir();
            if let Err(e) = fs::create_dir_all(&target_dir) {
                let _ = tx.send(AppEvent::DownloadFinished(Err(format!(
                    "Gagal membuat folder penyimpanan: {e}"
                ))));
                return;
            }

            let part_path = target_dir.join("cloudflared.exe.part");
            let final_path = target_dir.join("cloudflared.exe");

            let resp = match ureq::get(CLOUDFLARED_DOWNLOAD_URL)
                .set("User-Agent", "cf-tunnel-toggle/0.1")
                .call()
            {
                Ok(r) => r,
                Err(e) => {
                    let _ = tx.send(AppEvent::DownloadFinished(Err(format!(
                        "Gagal mengunduh: {e}"
                    ))));
                    return;
                }
            };

            let total = resp
                .header("Content-Length")
                .and_then(|v| v.parse::<u64>().ok());

            let mut file = match File::create(&part_path) {
                Ok(f) => f,
                Err(e) => {
                    let _ = tx.send(AppEvent::DownloadFinished(Err(format!(
                        "Gagal membuat file sementara: {e}"
                    ))));
                    return;
                }
            };

            let mut reader = resp.into_reader();
            let mut buf = [0u8; 32 * 1024];
            let mut downloaded: u64 = 0;
            let mut last_report = Instant::now();

            loop {
                match reader.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        if let Err(e) = file.write_all(&buf[..n]) {
                            let _ = tx.send(AppEvent::DownloadFinished(Err(format!(
                                "Gagal menulis file: {e}"
                            ))));
                            return;
                        }
                        downloaded += n as u64;
                        if last_report.elapsed() >= Duration::from_millis(120) {
                            let _ = tx.send(AppEvent::DownloadProgress { downloaded, total });
                            last_report = Instant::now();
                        }
                    }
                    Err(e) => {
                        let _ = tx.send(AppEvent::DownloadFinished(Err(format!(
                            "Koneksi terputus saat mengunduh: {e}"
                        ))));
                        return;
                    }
                }
            }

            drop(file);
            if final_path.exists() {
                let _ = fs::remove_file(&final_path);
            }
            if let Err(e) = fs::rename(&part_path, &final_path) {
                let _ = tx.send(AppEvent::DownloadFinished(Err(format!(
                    "Gagal memindahkan file ke lokasi akhir: {e}"
                ))));
                return;
            }

            let _ = tx.send(AppEvent::DownloadFinished(Ok(final_path)));
        });
    }

    fn start_tunnel(&mut self) {
        if self.child.is_some() {
            return;
        }

        let bin = match &self.cloudflared_path {
            Some(p) => p.clone(),
            None => {
                self.status = TunnelStatus::Error;
                self.last_error = Some("cloudflared.exe belum terpasang.".to_string());
                self.push_log("ERROR: cloudflared.exe belum ditemukan.".to_string());
                return;
            }
        };

        let mut cmd = Command::new(&bin);
        cmd.stdout(Stdio::piped()).stderr(Stdio::piped());

        #[cfg(target_os = "windows")]
        cmd.creation_flags(CREATE_NO_WINDOW);

        match self.config.mode {
            TunnelMode::Quick => {
                let url = self.config.local_url.trim();
                if url.is_empty() {
                    self.status = TunnelStatus::Error;
                    self.last_error = Some("Alamat lokal tidak boleh kosong.".to_string());
                    return;
                }
                cmd.args(["tunnel", "--no-autoupdate", "--url", url]);
                self.push_log(format!("Menjalankan Quick Tunnel untuk {url}..."));
                self.active_url = None;
            }
            TunnelMode::NamedToken => {
                let token = self.config.token.trim();
                if token.is_empty() {
                    self.status = TunnelStatus::Error;
                    self.last_error =
                        Some("Tunnel Token wajib diisi untuk mode Named Tunnel.".to_string());
                    return;
                }
                cmd.args(["tunnel", "--no-autoupdate", "run", "--token", token]);
                self.push_log("Menjalankan Named Tunnel menggunakan token...".to_string());
                let domain = self.config.custom_domain.trim();
                if !domain.is_empty() {
                    self.active_url = Some(normalize_url(domain));
                } else {
                    self.active_url = None;
                }
            }
        }

        if self.config_dirty {
            save_config(&self.config);
            self.config_dirty = false;
        }

        match cmd.spawn() {
            Ok(mut child) => {
                self.status = TunnelStatus::Connecting;
                self.last_error = None;
                self.connected_since = None;

                if let Some(stdout) = child.stdout.take() {
                    let tx = self.tx.clone();
                    thread::spawn(move || {
                        for line in BufReader::new(stdout).lines().flatten() {
                            let _ = tx.send(AppEvent::Log(line));
                        }
                    });
                }

                if let Some(stderr) = child.stderr.take() {
                    let tx = self.tx.clone();
                    thread::spawn(move || {
                        for line in BufReader::new(stderr).lines().flatten() {
                            let _ = tx.send(AppEvent::Log(line));
                        }
                    });
                }

                self.child = Some(child);
            }
            Err(e) => {
                self.status = TunnelStatus::Error;
                self.last_error = Some(format!("Gagal menjalankan cloudflared: {e}"));
                self.push_log(format!("ERROR: Gagal menjalankan proses: {e}"));
            }
        }
    }

    fn stop_tunnel(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
            self.push_log("Tunnel dimatikan. Koneksi ke Cloudflare telah diputus.".to_string());
        }
        self.status = TunnelStatus::Offline;
        self.connected_since = None;
        if self.config.mode == TunnelMode::Quick {
            self.active_url = None;
        }
    }

    fn poll_events(&mut self) {
        while let Ok(ev) = self.rx.try_recv() {
            match ev {
                AppEvent::Log(line) => {
                    if let Some(url) = extract_trycloudflare_url(&line) {
                        self.active_url = Some(url);
                        if self.status == TunnelStatus::Connecting {
                            self.status = TunnelStatus::Online;
                            self.connected_since = Some(Instant::now());
                        }
                    }

                    let lower = line.to_lowercase();
                    if lower.contains("registered tunnel connection")
                        || lower.contains("connection registered")
                    {
                        if self.status == TunnelStatus::Connecting {
                            self.status = TunnelStatus::Online;
                            self.connected_since = Some(Instant::now());
                        }
                    } else if lower.contains("failed to authenticate")
                        || lower.contains("invalid token")
                    {
                        self.last_error = Some("Token Cloudflare tidak valid.".to_string());
                    }

                    self.push_log(line);
                }
                AppEvent::DownloadProgress { downloaded, total } => {
                    self.download_progress = (downloaded, total);
                }
                AppEvent::DownloadFinished(result) => {
                    self.downloading = false;
                    match result {
                        Ok(path) => {
                            self.push_log(format!(
                                "Unduhan selesai! Tersimpan di: {}",
                                path.display()
                            ));
                            self.cloudflared_path = Some(path);
                            self.last_error = None;
                            self.show_toast("cloudflared.exe berhasil dipasang!");
                        }
                        Err(err) => {
                            self.last_error = Some(err.clone());
                            self.push_log(format!("ERROR: {err}"));
                        }
                    }
                }
            }
        }

        // Cek apakah proses anak sudah keluar
        let mut exited: Option<Option<i32>> = None;
        if let Some(child) = self.child.as_mut() {
            match child.try_wait() {
                Ok(Some(st)) => exited = Some(st.code()),
                Ok(None) => {}
                Err(_) => exited = Some(None),
            }
        }
        if let Some(code) = exited {
            self.child = None;
            self.connected_since = None;
            if self.status != TunnelStatus::Offline {
                self.status = TunnelStatus::Error;
                let msg = format!(
                    "cloudflared berhenti (kode: {:?}). Periksa log di bawah.",
                    code
                );
                self.last_error = Some(msg.clone());
                self.push_log(msg);
            }
        }

        if let Some((_, since)) = &self.status_toast {
            if since.elapsed() > Duration::from_secs(3) {
                self.status_toast = None;
            }
        }
    }
}

impl Drop for CfTunnelApp {
    fn drop(&mut self) {
        self.stop_tunnel();
        if self.config_dirty {
            save_config(&self.config);
        }
    }
}

fn apply_theme(ctx: &egui::Context) {
    let cf_orange = egui::Color32::from_rgb(243, 128, 32);
    let bg_main = egui::Color32::from_rgb(18, 21, 26);
    let bg_input = egui::Color32::from_rgb(13, 15, 19);
    let bg_widget = egui::Color32::from_rgb(38, 43, 52);
    let bg_widget_hover = egui::Color32::from_rgb(48, 55, 66);
    let border_subtle = egui::Color32::from_rgb(56, 63, 76);

    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = bg_main;
    visuals.window_fill = bg_main;
    visuals.extreme_bg_color = bg_input;
    visuals.faint_bg_color = egui::Color32::from_rgb(25, 29, 36);

    visuals.selection.bg_fill = cf_orange.linear_multiply(0.24);
    visuals.selection.stroke = egui::Stroke::new(1.0_f32, cf_orange);

    let r = egui::Rounding::same(UI_ROUNDING);
    visuals.widgets.noninteractive.rounding = r;
    visuals.widgets.inactive.rounding = r;
    visuals.widgets.inactive.bg_fill = bg_widget;
    visuals.widgets.inactive.weak_bg_fill = bg_widget;
    visuals.widgets.inactive.bg_stroke = egui::Stroke::new(1.0_f32, border_subtle);
    visuals.widgets.hovered.rounding = r;
    visuals.widgets.hovered.bg_fill = bg_widget_hover;
    visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.0_f32, cf_orange.linear_multiply(0.6));
    visuals.widgets.active.rounding = r;
    visuals.widgets.active.bg_fill = bg_widget_hover;
    visuals.widgets.active.bg_stroke = egui::Stroke::new(1.0_f32, cf_orange);
    visuals.widgets.open.rounding = r;

    ctx.set_visuals(visuals);

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.button_padding = egui::vec2(12.0, 6.0);
    ctx.set_style(style);
}

fn draw_status_badge(ui: &mut egui::Ui, label: &str, color: egui::Color32) {
    egui::Frame::none()
        .fill(color.linear_multiply(0.14))
        .stroke(egui::Stroke::new(1.0_f32, color.linear_multiply(0.85)))
        .rounding(egui::Rounding::same(UI_ROUNDING))
        .inner_margin(egui::Margin::symmetric(10.0, 5.0))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let (dot_rect, _) =
                    ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
                ui.painter()
                    .circle_filled(dot_rect.center(), 3.5_f32, color);
                ui.label(
                    egui::RichText::new(label)
                        .size(11.5)
                        .strong()
                        .color(color),
                );
            });
        });
}

impl eframe::App for CfTunnelApp {
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.stop_tunnel();
        if self.config_dirty {
            save_config(&self.config);
        }
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_events();

        if self.child.is_some() || self.downloading || self.status_toast.is_some() {
            ctx.request_repaint_after(Duration::from_millis(120));
        }

        let cf_orange = egui::Color32::from_rgb(243, 128, 32);
        let green = egui::Color32::from_rgb(34, 197, 94);
        let red = egui::Color32::from_rgb(239, 68, 68);
        let amber = egui::Color32::from_rgb(245, 158, 11);
        let muted = egui::Color32::from_rgb(148, 163, 184);
        let card_bg = egui::Color32::from_rgb(27, 31, 38);
        let border_col = egui::Color32::from_rgb(49, 55, 67);
        let r = egui::Rounding::same(UI_ROUNDING);

        // Footer tetap di bawah agar tidak pernah terpotong
        egui::TopBottomPanel::bottom("footer")
            .frame(
                egui::Frame::none()
                    .fill(egui::Color32::from_rgb(14, 16, 21))
                    .stroke(egui::Stroke::new(1.0_f32, border_col))
                    .inner_margin(egui::Margin::symmetric(18.0, 8.0)),
            )
            .show(ctx, |ui| {
                ui.label(
                    egui::RichText::new(
                        "Menutup jendela ini otomatis memutus tunnel (tidak berjalan di background atau Windows Service).",
                    )
                    .size(11.0)
                    .color(muted),
                );
            });

        egui::CentralPanel::default()
            .frame(
                egui::Frame::central_panel(&ctx.style())
                    .fill(egui::Color32::from_rgb(18, 21, 26))
                    .inner_margin(egui::Margin::symmetric(18.0, 14.0)),
            )
            .show(ctx, |ui| {
                // Header
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.label(
                            egui::RichText::new("Cloudflare Tunnel Toggle")
                                .size(20.0)
                                .strong()
                                .color(egui::Color32::WHITE),
                        );
                        ui.label(
                            egui::RichText::new(
                                "Kontrol manual ON/OFF - hanya terhubung saat kamu aktifkan",
                            )
                            .size(12.0)
                            .color(muted),
                        );
                    });

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let (label, color) = match self.status {
                            TunnelStatus::Offline => ("OFFLINE", muted),
                            TunnelStatus::Connecting => ("MENGHUBUNGKAN", amber),
                            TunnelStatus::Online => ("ONLINE", green),
                            TunnelStatus::Error => ("ERROR", red),
                        };
                        draw_status_badge(ui, label, color);
                    });
                });

                ui.add_space(12.0);

                // Banner jika cloudflared.exe belum ada
                if self.cloudflared_path.is_none() {
                    egui::Frame::none()
                        .fill(egui::Color32::from_rgb(48, 33, 20))
                        .stroke(egui::Stroke::new(1.0_f32, cf_orange.linear_multiply(0.9)))
                        .rounding(r)
                        .inner_margin(egui::Margin::same(12.0))
                        .show(ui, |ui| {
                            ui.label(
                                egui::RichText::new("cloudflared.exe belum terpasang di PC ini")
                                    .strong()
                                    .color(egui::Color32::WHITE),
                            );
                            ui.add_space(3.0);
                            ui.label(
                                egui::RichText::new(
                                    "Klik tombol di bawah untuk mengunduh versi resmi 64-bit dari GitHub Cloudflare.",
                                )
                                .size(12.0)
                                .color(egui::Color32::from_rgb(235, 220, 200)),
                            );
                            ui.add_space(8.0);
                            if self.downloading {
                                let (dl, total) = self.download_progress;
                                let dl_mb = dl as f64 / (1024.0 * 1024.0);
                                if let Some(t) = total {
                                    let t_mb = t as f64 / (1024.0 * 1024.0);
                                    let pct = (dl as f32 / t as f32).clamp(0.0, 1.0);
                                    ui.add(
                                        egui::ProgressBar::new(pct)
                                            .rounding(r)
                                            .text(format!("{dl_mb:.1} / {t_mb:.1} MB")),
                                    );
                                } else {
                                    ui.label(format!("Mengunduh... {dl_mb:.1} MB"));
                                }
                            } else {
                                ui.horizontal(|ui| {
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                egui::RichText::new("Download cloudflared.exe")
                                                    .strong()
                                                    .color(egui::Color32::BLACK),
                                            )
                                            .fill(cf_orange)
                                            .rounding(r)
                                            .min_size(egui::vec2(180.0, 30.0)),
                                        )
                                        .clicked()
                                    {
                                        self.start_download();
                                    }
                                    if ui
                                        .add(egui::Button::new("Cek ulang").rounding(r))
                                        .clicked()
                                    {
                                        self.cloudflared_path = find_cloudflared();
                                    }
                                });
                            }
                        });
                    ui.add_space(10.0);
                }

                // Card konfigurasi
                let is_running = self.child.is_some();
                egui::Frame::none()
                    .fill(card_bg)
                    .stroke(egui::Stroke::new(1.0_f32, border_col))
                    .rounding(r)
                    .inner_margin(egui::Margin::same(14.0))
                    .show(ui, |ui| {
                        ui.add_enabled_ui(!is_running, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(egui::RichText::new("Mode Tunnel:").size(12.5).strong());
                                if ui
                                    .selectable_value(
                                        &mut self.config.mode,
                                        TunnelMode::Quick,
                                        "Quick Tunnel (Tanpa Akun)",
                                    )
                                    .changed()
                                {
                                    self.config_dirty = true;
                                }
                                if ui
                                    .selectable_value(
                                        &mut self.config.mode,
                                        TunnelMode::NamedToken,
                                        "Named Tunnel (Token Domain)",
                                    )
                                    .changed()
                                {
                                    self.config_dirty = true;
                                }
                            });

                            ui.add_space(8.0);

                            match self.config.mode {
                                TunnelMode::Quick => {
                                    ui.label(
                                        egui::RichText::new(
                                            "URL Web Lokal (contoh: http://127.0.0.1:8000):",
                                        )
                                        .size(12.0)
                                        .color(muted),
                                    );
                                    ui.add_space(3.0);
                                    if ui
                                        .add_sized(
                                            [ui.available_width(), 30.0],
                                            egui::TextEdit::singleline(&mut self.config.local_url)
                                                .margin(egui::Margin::symmetric(8.0, 6.0))
                                                .hint_text("http://127.0.0.1:8000"),
                                        )
                                        .changed()
                                    {
                                        self.config_dirty = true;
                                    }
                                    ui.add_space(3.0);
                                    ui.label(
                                        egui::RichText::new(
                                            "URL publik sementara (*.trycloudflare.com) muncul otomatis saat aktif.",
                                        )
                                        .size(11.0)
                                        .color(muted),
                                    );
                                }
                                TunnelMode::NamedToken => {
                                    ui.label(
                                        egui::RichText::new(
                                            "Tunnel Token (dari Cloudflare Zero Trust > Tunnels):",
                                        )
                                        .size(12.0)
                                        .color(muted),
                                    );
                                    ui.add_space(3.0);
                                    ui.horizontal(|ui| {
                                        let btn_w = 96.0;
                                        let input_w = (ui.available_width() - btn_w - 8.0).max(120.0);
                                        let edit = egui::TextEdit::singleline(&mut self.config.token)
                                            .password(!self.show_token)
                                            .margin(egui::Margin::symmetric(8.0, 6.0))
                                            .hint_text("eyJhIjoi...");
                                        if ui.add_sized([input_w, 30.0], edit).changed() {
                                            self.config_dirty = true;
                                        }
                                        let toggle_lbl = if self.show_token {
                                            "Sembunyikan"
                                        } else {
                                            "Tampilkan"
                                        };
                                        if ui
                                            .add_sized(
                                                [btn_w, 30.0],
                                                egui::Button::new(toggle_lbl).rounding(r),
                                            )
                                            .clicked()
                                        {
                                            self.show_token = !self.show_token;
                                        }
                                    });
                                    ui.add_space(6.0);
                                    ui.label(
                                        egui::RichText::new(
                                            "Domain Publik (opsional, untuk tombol Buka di Browser):",
                                        )
                                        .size(12.0)
                                        .color(muted),
                                    );
                                    ui.add_space(3.0);
                                    if ui
                                        .add_sized(
                                            [ui.available_width(), 30.0],
                                            egui::TextEdit::singleline(
                                                &mut self.config.custom_domain,
                                            )
                                            .margin(egui::Margin::symmetric(8.0, 6.0))
                                            .hint_text("https://webkamu.domain.com"),
                                        )
                                        .changed()
                                    {
                                        self.config_dirty = true;
                                    }
                                }
                            }
                        });
                    });

                ui.add_space(10.0);

                // Tombol utama ON/OFF
                ui.horizontal(|ui| {
                    let can_start = self.cloudflared_path.is_some() && !self.downloading;
                    if is_running {
                        if ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new("MATIKAN TUNNEL (OFF)")
                                        .size(13.0)
                                        .strong()
                                        .color(egui::Color32::WHITE),
                                )
                                .fill(red)
                                .stroke(egui::Stroke::NONE)
                                .rounding(r)
                                .min_size(egui::vec2(196.0, 38.0)),
                            )
                            .clicked()
                        {
                            self.stop_tunnel();
                        }
                    } else if ui
                        .add_enabled(
                            can_start,
                            egui::Button::new(
                                egui::RichText::new("AKTIFKAN TUNNEL (ON)")
                                    .size(13.0)
                                    .strong()
                                    .color(egui::Color32::from_rgb(18, 21, 26)),
                            )
                            .fill(cf_orange)
                            .stroke(egui::Stroke::NONE)
                            .rounding(r)
                            .min_size(egui::vec2(196.0, 38.0)),
                        )
                        .clicked()
                    {
                        self.start_tunnel();
                    }

                    if let Some(since) = self.connected_since {
                        let secs = since.elapsed().as_secs();
                        let h = secs / 3600;
                        let m = (secs % 3600) / 60;
                        let s = secs % 60;
                        ui.add_space(8.0);
                        ui.label(
                            egui::RichText::new(format!("Aktif: {h:02}:{m:02}:{s:02}"))
                                .monospace()
                                .color(green),
                        );
                    }

                    if let Some((ref msg, _)) = self.status_toast {
                        ui.add_space(8.0);
                        ui.label(egui::RichText::new(msg).size(12.0).color(green));
                    }
                });

                if let Some(ref err) = self.last_error {
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new(format!("[!] {err}"))
                            .size(12.0)
                            .color(red),
                    );
                }

                // URL Publik
                if let Some(url) = self.active_url.clone() {
                    ui.add_space(8.0);
                    egui::Frame::none()
                        .fill(egui::Color32::from_rgb(18, 38, 27))
                        .stroke(egui::Stroke::new(1.0_f32, green.linear_multiply(0.6)))
                        .rounding(r)
                        .inner_margin(egui::Margin::symmetric(12.0, 8.0))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new("Alamat Publik:")
                                        .size(12.0)
                                        .color(muted),
                                );
                                ui.label(
                                    egui::RichText::new(&url)
                                        .monospace()
                                        .strong()
                                        .color(green),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui
                                            .add(egui::Button::new("Buka").rounding(r))
                                            .clicked()
                                        {
                                            let _ = open::that(&url);
                                        }
                                        if ui
                                            .add(egui::Button::new("Salin").rounding(r))
                                            .clicked()
                                        {
                                            ui.ctx().copy_text(url.clone());
                                            self.show_toast("URL disalin!");
                                        }
                                    },
                                );
                            });
                        });
                }

                ui.add_space(10.0);

                // Header Log
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Log Aktivitas").size(12.5).strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add(egui::Button::new("Bersihkan").rounding(r))
                            .clicked()
                        {
                            self.logs.clear();
                        }
                        ui.checkbox(&mut self.auto_scroll, "Auto-scroll");
                    });
                });
                ui.add_space(4.0);

                // Log box mengisi sisa ruang dengan rapi di atas footer
                let log_height = (ui.available_height() - 4.0).max(110.0);
                egui::Frame::none()
                    .fill(egui::Color32::from_rgb(12, 14, 18))
                    .stroke(egui::Stroke::new(1.0_f32, border_col))
                    .rounding(r)
                    .inner_margin(egui::Margin::same(10.0))
                    .show(ui, |ui| {
                        ui.set_min_height((log_height - 20.0).max(90.0));
                        egui::ScrollArea::vertical()
                            .max_height((log_height - 20.0).max(90.0))
                            .auto_shrink([false, false])
                            .stick_to_bottom(self.auto_scroll)
                            .show(ui, |ui| {
                                for line in &self.logs {
                                    ui.label(
                                        egui::RichText::new(line)
                                            .monospace()
                                            .size(11.5)
                                            .color(egui::Color32::from_rgb(198, 208, 222)),
                                    );
                                }
                            });
                    });
            });
    }
}

fn normalize_url(input: &str) -> String {
    if input.starts_with("http://") || input.starts_with("https://") {
        input.to_string()
    } else {
        format!("https://{input}")
    }
}

fn extract_trycloudflare_url(line: &str) -> Option<String> {
    let needle = "https://";
    let mut start = 0;
    while let Some(pos) = line[start..].find(needle) {
        let abs = start + pos;
        let rest = &line[abs..];
        let end = rest
            .find(|c: char| c.is_whitespace() || c == '|' || c == '"' || c == '\'' || c == ')')
            .unwrap_or(rest.len());
        let candidate = &rest[..end];
        if candidate.contains(".trycloudflare.com") {
            return Some(candidate.to_string());
        }
        start = abs + needle.len();
    }
    None
}

fn app_config_path() -> PathBuf {
    let base = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
    base.join("cf-tunnel-toggle").join("config.json")
}

fn app_local_data_dir() -> PathBuf {
    dirs::data_local_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("cf-tunnel-toggle")
}

fn load_config() -> AppConfig {
    let path = app_config_path();
    fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_config(cfg: &AppConfig) {
    let path = app_config_path();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(cfg) {
        let _ = fs::write(path, json);
    }
}

fn find_cloudflared() -> Option<PathBuf> {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let local = dir.join("cloudflared.exe");
            if local.is_file() {
                return Some(local);
            }
        }
    }

    let data_bin = app_local_data_dir().join("cloudflared.exe");
    if data_bin.is_file() {
        return Some(data_bin);
    }

    let mut cmd = Command::new("where");
    cmd.arg("cloudflared")
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);

    if let Ok(output) = cmd.output() {
        if output.status.success() {
            let stdout = String::from_utf8_lossy(&output.stdout);
            if let Some(first_line) = stdout.lines().next() {
                let p = PathBuf::from(first_line.trim());
                if p.is_file() {
                    return Some(p);
                }
            }
        }
    }

    None
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Cloudflare Tunnel Toggle")
            .with_inner_size([680.0, 560.0])
            .with_min_inner_size([540.0, 460.0]),
        ..Default::default()
    };

    eframe::run_native(
        "Cloudflare Tunnel Toggle",
        options,
        Box::new(|cc| Ok(Box::new(CfTunnelApp::new(cc)))),
    )
}
