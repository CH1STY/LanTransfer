#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
use eframe::egui;
mod theme;
use lan_transfer::core::*;
use lan_transfer::updater;
use serde::{Deserialize, Serialize};
use std::{
    path::PathBuf,
    sync::{
        atomic::Ordering,
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::{Duration, Instant},
};
use theme::{CORAL, GOLD, Icon, MINT};

#[derive(Default, Serialize, Deserialize, Clone)]
#[serde(default)]
struct Settings {
    selections: Vec<PathBuf>,
    peer_code: String,
    destination: String,
    files: Vec<Item>,
    selected: Vec<bool>,
    port: String,
    unfinished: bool,
    appearance: theme::Appearance,
    progress: ProgressSnapshot,
}
#[derive(Clone, Copy, Default, Serialize, Deserialize)]
#[serde(default)]
struct ProgressSnapshot {
    done: u64,
    total: u64,
    file_done: u64,
    file_total: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum TransferPhase {
    #[default]
    Idle,
    Downloading,
    Waiting,
    Pausing,
    Paused,
    Verifying,
    Complete,
    Attention,
}
impl TransferPhase {
    fn label(self) -> &'static str {
        match self {
            Self::Idle => "ready when you are",
            Self::Downloading => "downloading",
            Self::Waiting => "waiting for sender",
            Self::Pausing => "saving progress",
            Self::Paused => "paused",
            Self::Verifying => "verifying files",
            Self::Complete => "verified",
            Self::Attention => "needs attention",
        }
    }
}
fn progress_fraction(done: u64, total: u64, complete: bool) -> f32 {
    if complete {
        1.0
    } else if total == 0 {
        0.0
    } else {
        (done as f64 / total as f64).clamp(0.0, 1.0) as f32
    }
}

enum Event {
    UpdateChecked(Result<Option<updater::Release>, String>),
    UpdateDownloaded(Result<updater::Download, String>),
    Status(String),
    Shared(Share),
    ShareError(String),
    Public(Result<String, String>),
    Connected(Result<Vec<Item>, String>),
    Progress {
        done: u64,
        total: u64,
        file_done: u64,
        file_total: u64,
        text: String,
        speed: f64,
        phase: TransferPhase,
    },
    Finished(Result<(), String>),
}
struct App {
    update_checking: bool,
    update_installing: bool,
    update_status: String,
    update_release: Option<updater::Release>,
    update_dialog: bool,
    update_close: bool,
    settings: Settings,
    tx: Sender<Event>,
    rx: Receiver<Event>,
    share: Option<Share>,
    preparing: bool,
    connecting: bool,
    downloading: bool,
    share_stop: Stop,
    download_stop: Stop,
    share_status: String,
    status: String,
    public: Option<String>,
    ip_status: String,
    checking_ip: bool,
    ask_recheck: bool,
    done: u64,
    total: u64,
    file_done: u64,
    file_total: u64,
    speed: f64,
    phase: TransferPhase,
    show_local: bool,
    receive_tab: bool,
    search: String,
    local_address: String,
    scroll_top: bool,
    wide_layout: bool,
    #[cfg(test)]
    pause_bounds: Option<egui::Rect>,
}
impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::install(&cc.egui_ctx);
        let settings: Settings = load_json(&state_dir().join("settings.json"));
        settings.appearance.apply(&cc.egui_ctx);
        let mut app = Self::from_settings(settings);
        app.check_ip();
        app.check_updates();
        app
    }
    fn from_settings(mut settings: Settings) -> Self {
        if settings.port.is_empty() {
            settings.port = "8765".into();
        }
        if settings.selected.len() != settings.files.len() {
            settings.selected = vec![true; settings.files.len()];
        }
        let status = if settings.unfinished {
            "Saved download found. Click Resume to continue in the same folder."
        } else {
            "Paste a connection code to get started."
        }
        .into();
        let phase = if settings.unfinished {
            TransferPhase::Paused
        } else {
            TransferPhase::Idle
        };
        let progress = if settings.unfinished {
            settings.progress
        } else {
            ProgressSnapshot::default()
        };
        let (tx, rx) = mpsc::channel();
        Self {
            update_checking: false,
            update_installing: false,
            update_status: String::new(),
            update_release: None,
            update_dialog: false,
            update_close: false,
            settings,
            tx,
            rx,
            share: None,
            preparing: false,
            connecting: false,
            downloading: false,
            share_stop: flag(),
            download_stop: flag(),
            share_status: "Select files or folders to share.".into(),
            status,
            public: None,
            ip_status: String::new(),
            checking_ip: false,
            ask_recheck: false,
            done: progress.done.min(progress.total),
            total: progress.total,
            file_done: progress.file_done.min(progress.file_total),
            file_total: progress.file_total,
            speed: 0.0,
            phase,
            show_local: false,
            receive_tab: false,
            search: String::new(),
            local_address: local_ip(),
            scroll_top: false,
            wide_layout: true,
            #[cfg(test)]
            pause_bounds: None,
        }
    }
    fn persist(&mut self) -> bool {
        self.settings.progress = ProgressSnapshot {
            done: self.done,
            total: self.total,
            file_done: self.file_done,
            file_total: self.file_total,
        };
        match save_json(&state_dir().join("settings.json"), &self.settings) {
            Ok(()) => true,
            Err(e) => {
                self.status = format!("Could not save session: {e}");
                false
            }
        }
    }
    fn check_ip(&mut self) {
        if self.checking_ip {
            return;
        }
        self.checking_ip = true;
        self.ip_status = "Checking public IP…".into();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let _ = tx.send(Event::Public(public_ip().map_err(|e| e.to_string())));
        });
    }
    fn check_updates(&mut self) {
        if self.update_checking || self.update_installing {
            return;
        }
        self.update_checking = true;
        self.update_status = "Checking GitHub for stable releases…".into();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let _ = tx.send(Event::UpdateChecked(
                updater::check().map_err(|e| format!("{e:#}")),
            ));
        });
    }
    fn can_update(&self) -> bool {
        !self.downloading && !self.preparing && !self.connecting && self.share.is_none()
    }
    fn start_update(&mut self) {
        if !self.can_update() || self.update_installing {
            return;
        }
        let Some(release) = self.update_release.clone() else {
            return;
        };
        if !self.persist() {
            self.update_status =
                "Could not save your session. Resolve the save error before updating.".into();
            return;
        }
        self.update_installing = true;
        self.update_status = "Downloading and verifying the Windows update…".into();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let _ = tx.send(Event::UpdateDownloaded(
                updater::download(&release).map_err(|e| format!("{e:#}")),
            ));
        });
    }
    fn update_sidebar_ui(&mut self, ui: &mut egui::Ui, compact: bool) {
        let available = self.update_release.is_some();
        let busy = self.update_checking || self.update_installing;
        let label = if self.update_installing {
            "Updating…"
        } else if self.update_checking {
            "Checking…"
        } else if available {
            "Update and restart"
        } else {
            "Check for updates"
        };
        if !compact {
            theme::muted(ui, "APP UPDATES");
            ui.add_space(4.0);
        }
        let clicked = ui
            .add_enabled_ui(!busy, |ui| {
                if compact {
                    theme::nav(ui, label, Icon::Receive, available).clicked()
                } else {
                    let colors = theme::palette(ui);
                    ui.add_sized(
                        [ui.available_width(), 40.0],
                        egui::Button::new(egui::RichText::new(label).size(12.0).color(
                            if available {
                                egui::Color32::WHITE
                            } else {
                                colors.ink
                            },
                        ))
                        .fill(if available {
                            colors.primary
                        } else {
                            colors.canvas
                        })
                        .stroke(egui::Stroke::new(1.0_f32, colors.line))
                        .corner_radius(9),
                    )
                    .on_hover_text(&self.update_status)
                    .clicked()
                }
            })
            .inner;
        if clicked {
            if available {
                self.update_dialog = true;
            } else {
                self.check_updates();
            }
        }
        if !compact && !self.update_status.is_empty() {
            let status = if self.update_installing {
                "Downloading & verifying…".into()
            } else if self.update_checking {
                "Checking stable releases…".into()
            } else if let Some(release) = &self.update_release {
                format!("{} available", release.tag_name)
            } else if self.update_status.starts_with("You are up to date") {
                "You're up to date".into()
            } else {
                "Check failed. Try again.".into()
            };
            ui.add(
                egui::Label::new(
                    egui::RichText::new(status)
                        .size(11.0)
                        .color(theme::palette(ui).muted),
                )
                .wrap(),
            )
            .on_hover_text(&self.update_status);
        }
    }
    fn update_ui(&mut self, ctx: &egui::Context) {
        if self.update_dialog {
            let modal = egui::Modal::new("app-update".into()).show(ctx, |ui| {
                ui.set_width((ctx.content_rect().width() - 64.0).min(460.0));
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                ui.heading("A new stable release is available");
                if let Some(release) = &self.update_release {
                    ui.label(format!("Version {} → {}", updater::VERSION, release.tag_name));
                    egui::ScrollArea::vertical().max_height(180.0).show(ui, |ui| {
                        ui.add(egui::Label::new(release.body.as_deref().unwrap_or("A new Windows release is ready.")).wrap());
                    });
                }
                ui.add_space(8.0);
                ui.label("The download will be SHA-256 verified, then the app will update and restart. Your saved session is kept.");
                if !self.can_update() { ui.colored_label(GOLD, "Pause your download and stop sharing before updating."); }
                ui.add(egui::Label::new(&self.update_status).wrap());
                ui.horizontal(|ui| {
                    if ui.add_enabled(self.can_update() && !self.update_installing, egui::Button::new("Update and restart")).clicked() {
                        self.start_update();
                    }
                    if !self.update_installing && ui.button("Later").clicked() { self.update_dialog = false; }
                    if self.update_installing { ui.spinner(); }
                });
            });
            if modal.should_close() && !self.update_installing {
                self.update_dialog = false;
            }
        }
        if self.update_close {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
    fn start_share(&mut self, recheck: bool) {
        let Ok(port) = self.settings.port.parse::<u16>() else {
            self.share_status = "Enter a valid port (1–65535).".into();
            return;
        };
        if port == 0 {
            self.share_status = "Choose a port from 1 to 65535.".into();
            return;
        }
        self.preparing = true;
        self.share_stop = flag();
        self.share_status = "Preparing files…".into();
        self.persist();
        let (selections, stop, tx, public) = (
            self.settings.selections.clone(),
            self.share_stop.clone(),
            self.tx.clone(),
            self.public.clone(),
        );
        thread::spawn(move || {
            let result = (|| -> anyhow::Result<Share> {
                let mut cache: Cache = load_json(&state_dir().join("checksums.json"));
                let result = catalog(&selections, &mut cache, recheck, &stop, |s| {
                    let _ = tx.send(Event::Status(s));
                });
                save_json(&state_dir().join("checksums.json"), &cache)?;
                let sources = result?;
                anyhow::ensure!(!stopped(&stop), "Preparation cancelled");
                start_share(sources, port, public, &state_dir().join("identity.json"))
            })();
            let _ = tx.send(match result {
                Ok(s) => Event::Shared(s),
                Err(e) => Event::ShareError(e.to_string()),
            });
        });
    }
    fn connect(&mut self) {
        self.connecting = true;
        self.status = "Connecting…".into();
        let (code, tx) = (self.settings.peer_code.clone(), self.tx.clone());
        thread::spawn(move || {
            let result = Peer::new(&code)
                .and_then(|p| p.files())
                .map_err(|e| e.to_string());
            let _ = tx.send(Event::Connected(result));
        });
    }
    fn download(&mut self) {
        if !PathBuf::from(&self.settings.destination).is_dir() {
            self.status = "Choose an existing download folder.".into();
            return;
        }
        let items: Vec<Item> = self
            .settings
            .files
            .iter()
            .zip(&self.settings.selected)
            .filter(|(_, selected)| **selected)
            .map(|(i, _)| i.clone())
            .collect();
        if items.is_empty() {
            self.status = "Select at least one file.".into();
            return;
        }
        if let Err(e) = Peer::new(&self.settings.peer_code) {
            self.status = e.to_string();
            return;
        }
        self.settings.unfinished = true;
        if !self.persist() {
            return;
        }
        self.downloading = true;
        self.scroll_top = true;
        self.download_stop = flag();
        self.status = "Finding saved progress in this folder…".into();
        self.done = 0;
        self.file_done = 0;
        self.file_total = 0;
        self.phase = TransferPhase::Downloading;
        self.total = items.iter().map(|i| i.size).sum();
        self.speed = 0.0;
        let (settings, stop, tx) = (
            self.settings.clone(),
            self.download_stop.clone(),
            self.tx.clone(),
        );
        thread::spawn(move || {
            let result = (|| -> anyhow::Result<()> {
                let peer = Peer::new(&settings.peer_code)?;
                let total: u64 = items.iter().map(|i| i.size).sum();
                let mut complete = 0;
                for item in &items {
                    loop {
                        anyhow::ensure!(
                            !stopped(&stop),
                            "Paused — your progress is saved. Click Resume whenever you're ready."
                        );
                        let mut baseline = None;
                        let mut saved_done = 0;
                        let started = Instant::now();
                        let mut last = Instant::now() - Duration::from_secs(1);
                        let result = peer.download(
                            item,
                            &PathBuf::from(&settings.destination),
                            &stop,
                            |done, phase| {
                                saved_done = done;
                                let base = *baseline.get_or_insert(done);
                                if last.elapsed() >= Duration::from_millis(100) || done == item.size
                                {
                                    last = Instant::now();
                                    let _ = tx.send(Event::Progress {
                                        done: complete + done,
                                        total,
                                        file_done: done,
                                        file_total: item.size,
                                        text: format!("{phase} · {}", item.path),
                                        phase: if phase == "Verifying checksum" {
                                            TransferPhase::Verifying
                                        } else {
                                            TransferPhase::Downloading
                                        },
                                        speed: (done.saturating_sub(base)) as f64
                                            / started.elapsed().as_secs_f64().max(0.1),
                                    });
                                }
                            },
                        );
                        if result.is_err() {
                            let _ = tx.send(Event::Progress {
                                done: complete + saved_done,
                                total,
                                file_done: saved_done,
                                file_total: item.size,
                                text: format!("Saved progress · {}", item.path),
                                speed: 0.0,
                                phase: if stopped(&stop) {
                                    TransferPhase::Paused
                                } else {
                                    TransferPhase::Downloading
                                },
                            });
                        }
                        match result {
                            Ok(()) => break,
                            Err(e) if stopped(&stop) => return Err(e),
                            Err(e) => {
                                let message = e.to_string();
                                // Connectivity and paused senders are retried; local file errors need user action.
                                if !retryable(&e) {
                                    return Err(e);
                                }
                                let _ = tx.send(Event::Progress {
                                    done: complete + saved_done,
                                    total,
                                    file_done: saved_done,
                                    file_total: item.size,
                                    phase: TransferPhase::Waiting,
                                    text: format!("Waiting for sender — saved bytes are safe. Retrying in 3s. {message}"),
                                    speed: 0.0,
                                });
                                for _ in 0..30 {
                                    if stopped(&stop) {
                                        break;
                                    }
                                    thread::sleep(Duration::from_millis(100));
                                }
                            }
                        }
                    }
                    complete += item.size;
                }
                Ok(())
            })();
            let _ = tx.send(Event::Finished(result.map_err(|e| e.to_string())));
        });
    }
    fn events(&mut self) {
        while let Ok(event) = self.rx.try_recv() {
            match event {
                Event::UpdateChecked(result) => {
                    self.update_checking = false;
                    match result {
                        Ok(Some(release)) => {
                            self.update_status =
                                format!("Stable release {} is available.", release.tag_name);
                            self.update_release = Some(release);
                            self.update_dialog = true;
                        }
                        Ok(None) => {
                            self.update_status = "You are up to date with stable releases.".into();
                            self.update_release = None;
                        }
                        Err(error) => self.update_status = format!("Update check failed: {error}"),
                    }
                }
                Event::UpdateDownloaded(result) => {
                    self.update_installing = false;
                    match result {
                        Ok(download) => {
                            if !self.can_update() || !self.persist() {
                                self.update_status = "Session changed while downloading. Stop transfers and retry the update.".into();
                                let _ = std::fs::remove_dir_all(&download.directory);
                            } else {
                                match updater::install(&download) {
                                    Ok(()) => self.update_close = true,
                                    Err(error) => {
                                        self.update_status =
                                            format!("Could not install update: {error:#}")
                                    }
                                }
                            }
                        }
                        Err(error) => self.update_status = format!("Update failed: {error}"),
                    }
                }
                Event::Status(s) => self.share_status = s,
                Event::Shared(s) => {
                    self.preparing = false;
                    if stopped(&self.share_stop) {
                        drop(s);
                    } else {
                        self.share_status = "Sharing is live. Keep this app open; interrupted receivers can resume later.".into();
                        self.share = Some(s);
                    }
                }
                Event::ShareError(e) => {
                    self.preparing = false;
                    self.share_status = e;
                }
                Event::Public(result) => {
                    self.checking_ip = false;
                    match result {
                        Ok(ip) => {
                            self.ip_status = format!("Public IP: {ip}");
                            self.public = Some(ip);
                        }
                        Err(e) => {
                            self.ip_status = e;
                            self.public = None;
                        }
                    }
                }
                Event::Connected(result) => {
                    self.connecting = false;
                    match result {
                        Ok(files) => {
                            self.settings.selected = files
                                .iter()
                                .map(|f| {
                                    self.settings
                                        .files
                                        .iter()
                                        .position(|old| {
                                            old.path == f.path && old.sha256 == f.sha256
                                        })
                                        .and_then(|i| self.settings.selected.get(i))
                                        .copied()
                                        .unwrap_or(true)
                                })
                                .collect();
                            self.settings.files = files;
                            self.search.clear();
                            if !self.settings.unfinished {
                                self.phase = TransferPhase::Idle;
                                self.done = 0;
                                self.total = 0;
                                self.file_done = 0;
                                self.file_total = 0;
                            }
                            self.status =
                                "Connected. Choose files and a folder, then Download / Resume."
                                    .into();
                            self.persist();
                        }
                        Err(e) => self.status = e,
                    }
                }
                Event::Progress {
                    done,
                    total,
                    file_done,
                    file_total,
                    text,
                    speed,
                    phase,
                } => {
                    self.phase = phase;
                    self.done = done.min(total);
                    self.total = total;
                    self.file_done = file_done.min(file_total);
                    self.file_total = file_total;
                    self.status = text;
                    self.speed = speed;
                }
                Event::Finished(result) => {
                    self.downloading = false;
                    self.speed = 0.0;
                    match result {
                        Ok(()) => {
                            self.settings.unfinished = false;
                            self.phase = TransferPhase::Complete;
                            self.done = self.total;
                            self.file_done = self.file_total;
                            self.status =
                                "Complete — all selected files saved and SHA-256 verified.".into();
                        }
                        Err(e) => {
                            self.phase = if stopped(&self.download_stop) {
                                TransferPhase::Paused
                            } else {
                                TransferPhase::Attention
                            };
                            self.status = e;
                        }
                    }
                    self.persist();
                }
            }
        }
    }
    fn add_files(&mut self, folder: bool) {
        if folder {
            if let Some(path) = rfd::FileDialog::new().pick_folder() {
                if !self.settings.selections.contains(&path) {
                    self.settings.selections.push(path);
                }
            }
        } else if let Some(paths) = rfd::FileDialog::new().pick_files() {
            for path in paths {
                if !self.settings.selections.contains(&path) {
                    self.settings.selections.push(path);
                }
            }
        }
        self.persist();
    }
    fn selection_stats(&self) -> [usize; 4] {
        let mut counts = [0; 4];
        for path in &self.settings.selections {
            let (_, _, kind) = theme::file_kind(path);
            counts[match kind {
                "Folder" => 3,
                "Audio" | "Photo" => 1,
                "Video" => 2,
                _ => 0,
            }] += 1;
        }
        counts
    }
    fn header_ui(&mut self, ui: &mut egui::Ui) {
        let c = theme::palette(ui);
        let width = ui.available_width();
        let show_status = width >= 760.0;
        let rect = ui.available_rect_before_wrap();
        let cy = rect.center().y;
        let theme_rect = egui::Rect::from_center_size(
            egui::pos2(rect.right() - 74.0, cy),
            egui::vec2(148.0, 38.0),
        );
        let search_rect = egui::Rect::from_center_size(
            egui::pos2(rect.left() + 144.0, cy),
            egui::vec2(288.0, 38.0),
        );
        ui.painter().rect_filled(search_rect, 19, c.input);
        theme::draw_icon(
            ui.painter(),
            egui::Rect::from_center_size(
                egui::pos2(rect.left() + 21.0, cy),
                egui::vec2(16.0, 16.0),
            ),
            Icon::Search,
            c.muted,
        );
        let mut field = search_rect.shrink2(egui::vec2(12.0, 7.0));
        field.min.x += 26.0;
        ui.put(
            field,
            egui::TextEdit::singleline(&mut self.search)
                .frame(false)
                .hint_text("Search files...")
                .desired_width(field.width())
                .vertical_align(egui::Align::Center),
        );
        if show_status {
            let status = if self.downloading {
                "TRANSFERRING"
            } else if self
                .share
                .as_ref()
                .is_some_and(|share| stopped(&share.pause))
            {
                "SHARING PAUSED"
            } else if self.share.is_some() {
                "SHARING LIVE"
            } else {
                "ENCRYPTED TRANSFERS"
            };
            let badge = egui::Rect::from_center_size(
                egui::pos2(theme_rect.left() - 91.0, cy),
                egui::vec2(154.0, 38.0),
            );
            ui.painter()
                .rect_filled(badge, 19, c.accent.gamma_multiply(0.12));
            ui.painter().text(
                badge.center(),
                egui::Align2::CENTER_CENTER,
                status,
                egui::FontId::proportional(11.0),
                c.accent,
            );
        }
        let mut theme_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(theme_rect)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        let ui = &mut theme_ui;
        let before = self.settings.appearance;
        egui::ComboBox::from_id_salt("appearance")
            .selected_text(format!("Theme: {}", self.settings.appearance.label()))
            .width(148.0)
            .show_ui(ui, |ui| {
                ui.selectable_value(
                    &mut self.settings.appearance,
                    theme::Appearance::System,
                    "System default",
                );
                ui.selectable_value(
                    &mut self.settings.appearance,
                    theme::Appearance::Light,
                    "Light",
                );
                ui.selectable_value(
                    &mut self.settings.appearance,
                    theme::Appearance::Dark,
                    "Dark",
                );
            });
        if before != self.settings.appearance {
            self.settings.appearance.apply(ui.ctx());
            self.persist();
            ui.ctx().request_repaint();
        }
    }
    fn share_ui(&mut self, ui: &mut egui::Ui) {
        let colors = theme::palette(ui);
        let editable = self.share.is_none() && !self.preparing;
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.heading("Share files");
                theme::muted(ui, "A little distance. No extra copies in the cloud.");
            });
        });
        ui.add_space(14.0);
        let counts = self.selection_stats();
        let categories = [
            ("Documents", Icon::File, colors.accent),
            ("Photos & audio", Icon::Image, MINT),
            ("Videos", Icon::Video, CORAL),
            ("Folders", Icon::Folder, GOLD),
        ];
        let columns = if ui.available_width() < 600.0 { 2 } else { 4 };
        let width = (ui.available_width() - (columns - 1) as f32 * 10.0) / columns as f32;
        for (row, items) in categories.chunks(columns).enumerate() {
            ui.horizontal(|ui| {
                for (col, (name, kind, color)) in items.iter().enumerate() {
                    let i = row * columns + col;
                    theme::stat_card(ui, width, name, counts[i], *kind, *color, i == 0);
                }
            });
        }
        ui.add_space(14.0);
        theme::card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.set_height(38.0);
                theme::title(ui, "Selected files");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_enabled_ui(editable, |ui| {
                        if ui.add(theme::primary(ui, "+ Add files")).clicked() {
                            self.add_files(false);
                        }
                        if ui.button("Add folder").clicked() {
                            self.add_files(true);
                        }
                    });
                });
            });
            ui.add_space(8.0);
            let query = self.search.to_lowercase();
            let paths: Vec<_> = self
                .settings
                .selections
                .iter()
                .filter(|p| p.to_string_lossy().to_lowercase().contains(&query))
                .cloned()
                .collect();
            if paths.is_empty() {
                ui.add_space(25.0);
                ui.vertical_centered(|ui| {
                    theme::icon(ui, Icon::Folder, 58.0, GOLD);
                    theme::title(
                        ui,
                        if self.search.is_empty() {
                            "Make room for your next transfer"
                        } else {
                            "No matching files"
                        },
                    );
                    theme::muted(
                        ui,
                        if self.search.is_empty() {
                            "Add files or a folder to get started."
                        } else {
                            "Try a different name or clear the search."
                        },
                    );
                });
                ui.add_space(28.0);
            } else {
                let mut remove = None;
                egui::ScrollArea::vertical()
                    .id_salt("sources")
                    .min_scrolled_height(212.0)
                    .max_height(212.0)
                    .show(ui, |ui| {
                        for path in &paths {
                            egui::Frame::new()
                                .fill(colors.canvas)
                                .corner_radius(10)
                                .inner_margin(10)
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.horizontal(|ui| {
                                        let (icon, color, kind) = theme::file_kind(path);
                                        let color = theme::file_color(ui, color);
                                        let (tile, _) = ui.allocate_exact_size(
                                            egui::vec2(42.0, 42.0),
                                            egui::Sense::hover(),
                                        );
                                        ui.painter().rect_filled(
                                            tile,
                                            8,
                                            color.gamma_multiply(0.13),
                                        );
                                        theme::draw_icon(
                                            ui.painter(),
                                            tile.shrink(9.0),
                                            icon,
                                            color,
                                        );
                                        let name_width = ui.available_width() - 104.0;
                                        ui.vertical(|ui| {
                                            ui.set_width(name_width);
                                            ui.spacing_mut().item_spacing.y = 3.0;
                                            let name = path
                                                .file_name()
                                                .unwrap_or(path.as_os_str())
                                                .to_string_lossy();
                                            ui.add(
                                                egui::Label::new(
                                                    egui::RichText::new(name).strong(),
                                                )
                                                .truncate(),
                                            )
                                            .on_hover_text(path.display().to_string());
                                            let detail = if path.is_dir() {
                                                "Folder structure preserved".into()
                                            } else {
                                                path.metadata()
                                                    .map(|m| bytes(m.len()))
                                                    .unwrap_or_else(|_| "Unavailable".into())
                                            };
                                            theme::muted(ui, format!("{kind}  |  {detail}"));
                                        });
                                        if ui
                                            .add_enabled(editable, egui::Button::new("Remove"))
                                            .clicked()
                                        {
                                            remove = Some(path.clone());
                                        }
                                    });
                                });
                        }
                    });
                if let Some(path) = remove {
                    self.settings.selections.retain(|p| p != &path);
                    self.persist();
                }
            }
            ui.separator();
            ui.horizontal(|ui| {
                ui.set_height(38.0);
                theme::muted(
                    ui,
                    format!("{} items in your selection", self.settings.selections.len()),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add_enabled(
                            editable && !self.settings.selections.is_empty(),
                            egui::Button::new("Clear selection"),
                        )
                        .clicked()
                    {
                        self.settings.selections.clear();
                        self.search.clear();
                        self.persist();
                    }
                });
            });
        });
        ui.add_space(8.0);
        if !self.wide_layout {
            self.share_rail(ui);
            ui.add_space(14.0);
        }
        theme::card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            theme::title(ui, "Connection settings");
            ui.horizontal_wrapped(|ui| {
                ui.set_height(38.0);
                theme::icon(ui, Icon::Link, 20.0, colors.accent);
                ui.label(format!(
                    "Public IP   {}",
                    self.public.as_deref().unwrap_or("Unavailable")
                ));
                ui.separator();
                ui.label(format!("Local IP   {}", self.local_address));
                if ui
                    .add_enabled(
                        editable && !self.checking_ip,
                        egui::Button::new(if self.checking_ip {
                            "Checking..."
                        } else {
                            "Refresh IP"
                        }),
                    )
                    .clicked()
                {
                    self.check_ip();
                }
            });
            if self.public.is_none() {
                theme::muted(ui, &self.ip_status);
            }
            ui.horizontal(|ui| {
                ui.set_height(38.0);
                ui.label("Sharing port");
                ui.add_enabled(
                    editable,
                    egui::TextEdit::singleline(&mut self.settings.port)
                        .margin(egui::Margin::symmetric(10, 9))
                        .desired_width(58.0),
                );
                theme::muted(
                    ui,
                    "Internet sharing requires port forwarding and firewall access.",
                );
            });
        });
    }
    fn share_rail(&mut self, ui: &mut egui::Ui) {
        let colors = theme::palette(ui);
        theme::card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            theme::title(ui, "Sharing link");
            ui.add_space(5.0);
            if let Some(share) = self.share.as_ref() {
                theme::badge(
                    ui,
                    if stopped(&share.pause) { "PAUSED" } else { "LIVE" },
                    if stopped(&share.pause) { colors.accent } else { egui::Color32::from_rgb(51, 155, 113) },
                );
                ui.checkbox(&mut self.show_local, "Use local address");
                let code = if self.show_local { &share.local_code } else { &share.code };
                if ui.add_sized([ui.available_width(), 38.0], theme::primary(ui, "Copy private link")).clicked() {
                    ui.ctx().copy_text(code.clone());
                }
                egui::CollapsingHeader::new("View full connection code").show(ui, |ui| {
                    egui::ScrollArea::vertical().id_salt("private-code").max_height(96.0).show(ui, |ui| {
                        ui.add(egui::Label::new(egui::RichText::new(code).monospace()).wrap().selectable(true));
                    });
                });
                let upload = share.upload.lock().unwrap().clone();
                ui.add_space(6.0);
                if upload.path.is_empty() {
                    theme::muted(ui, "Waiting for a receiver");
                } else {
                    ui.add(egui::Label::new(&upload.path).truncate()).on_hover_text(&upload.path);
                }
                progress_bar(ui, upload.done, upload.total, upload.status == "Sent to connection");
                theme::muted(ui, &upload.status);
                let pause = share.pause.clone();
                let paused = stopped(&pause);
                if ui.button(if paused { "Resume sharing" } else { "Pause sharing" }).clicked() {
                    pause.store(!paused, Ordering::Relaxed);
                }
                if ui.button("Stop sharing").clicked() {
                    self.share = None;
                    self.share_status = "Sharing stopped. Receivers can resume when you start again.".into();
                }
            } else {
                theme::muted(ui, "Create a private link for your selected files. Only people with the link can receive them.");
                ui.add_space(8.0);
                if ui
                    .add_enabled(
                        !self.preparing && !self.checking_ip && !self.settings.selections.is_empty(),
                        theme::primary(ui, "Start sharing").min_size(egui::vec2(ui.available_width(), 40.0)),
                    )
                    .clicked()
                {
                    self.ask_recheck = true;
                }
                if self.preparing {
                    ui.spinner();
                    if ui.button("Cancel preparation").clicked() {
                        self.share_stop.store(true, Ordering::Relaxed);
                    }
                }
            }
            ui.add_space(5.0);
            if self.share.is_some() {
                theme::muted(ui, "Keep the app open while sharing.");
            } else if self.checking_ip {
                theme::muted(ui, "Checking public IP...");
            } else if self.share_status != "Select files or folders to share." || self.settings.selections.is_empty() {
                theme::muted(ui, &self.share_status);
            }
        });
        if !self.wide_layout {
            return;
        }
        ui.add_space(14.0);
        theme::card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                theme::title(ui, "Share overview");
            });
            let counts = self.selection_stats();
            theme::donut(
                ui,
                &counts,
                &self.settings.selections.len().to_string(),
                "selected items",
            );
            for (i, name) in ["Documents", "Photos & audio", "Videos", "Folders"]
                .iter()
                .enumerate()
            {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
                    ui.painter()
                        .rect_filled(r, 2, [colors.accent, MINT, CORAL, GOLD][i]);
                    ui.label(egui::RichText::new(*name).size(12.0));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            egui::RichText::new(counts[i].to_string())
                                .size(12.0)
                                .color(colors.muted),
                        );
                    });
                });
            }
        });
    }
    fn receive_ui(&mut self, ui: &mut egui::Ui) {
        let colors = theme::palette(ui);
        ui.heading("Receive files");
        theme::muted(
            ui,
            "Pick up where you left off. Your saved progress comes with you.",
        );
        ui.add_space(14.0);
        theme::card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            theme::title(ui, "Connect to a sender");
            theme::muted(
                ui,
                "Paste the complete private link from the person sharing.",
            );
            ui.add_enabled_ui(!self.downloading && !self.connecting, |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.settings.peer_code)
                        .hint_text("https://address:port#connection-code")
                        .margin(egui::Margin::symmetric(10, 9))
                        .desired_width(ui.available_width()),
                );
                if ui
                    .add(theme::primary(
                        ui,
                        if self.connecting {
                            "Connecting…"
                        } else {
                            "Connect / Refresh files"
                        },
                    ))
                    .clicked()
                {
                    self.connect();
                }
                ui.add_space(6.0);
                ui.label(egui::RichText::new("Download folder").strong().size(12.0));
                ui.horizontal(|ui| {
                    let width = (ui.available_width() - 102.0).max(80.0);
                    ui.add(
                        egui::TextEdit::singleline(&mut self.settings.destination)
                            .hint_text("Choose where your files belong")
                            .margin(egui::Margin::symmetric(10, 9))
                            .desired_width(width),
                    );
                    if ui.button("Browse").clicked() {
                        if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                            self.settings.destination = folder.display().to_string();
                            self.persist();
                        }
                    }
                });
                theme::muted(ui, "Choose the same folder to resume a previous download.");
            });
        });
        ui.add_space(14.0);
        theme::card(ui).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.set_height(38.0);
                theme::title(ui, "Available files");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_enabled_ui(
                        !self.downloading && !self.connecting && !self.settings.files.is_empty(),
                        |ui| {
                            if ui.button("Select none").clicked() {
                                self.settings.selected.fill(false);
                            }
                            if ui.button("Select all").clicked() {
                                self.settings.selected.fill(true);
                            }
                        },
                    );
                });
            });
            ui.add_space(6.0);
            if !self.settings.files.is_empty()
                && !self.search.is_empty()
                && !self.settings.files.iter().any(|item| {
                    item.path
                        .to_lowercase()
                        .contains(&self.search.to_lowercase())
                })
            {
                theme::title(ui, "No matching files");
                theme::muted(ui, "Try a different name or clear the search.");
            } else if self.settings.files.is_empty() {
                ui.add_space(23.0);
                ui.vertical_centered(|ui| {
                    theme::icon(ui, Icon::Receive, 48.0, colors.accent);
                    theme::title(ui, "Your files will appear here");
                    theme::muted(ui, "Connect to a sender to see what is ready to download.");
                });
                ui.add_space(25.0);
            } else {
                egui::ScrollArea::vertical()
                    .id_salt("remote-files")
                    .min_scrolled_height(260.0)
                    .max_height(260.0)
                    .show(ui, |ui| {
                        let query = self.search.to_lowercase();
                        for (item, selected) in
                            self.settings.files.iter().zip(&mut self.settings.selected)
                        {
                            if !item.path.to_lowercase().contains(&query) {
                                continue;
                            }
                            ui.add_enabled_ui(!self.downloading && !self.connecting, |ui| {
                                ui.horizontal(|ui| {
                                    ui.checkbox(selected, "");
                                    let (kind, color, _) =
                                        theme::file_kind(&PathBuf::from(&item.path));
                                    theme::icon(ui, kind, 23.0, theme::file_color(ui, color));
                                    ui.add_sized(
                                        [(ui.available_width() - 85.0).max(40.0), 22.0],
                                        egui::Label::new(&item.path).truncate(),
                                    )
                                    .on_hover_text(&item.path);
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            theme::muted(ui, bytes(item.size));
                                        },
                                    );
                                });
                            });
                            ui.separator();
                        }
                    });
            }
        });
    }
    fn receive_rail(&mut self, ui: &mut egui::Ui) {
        let compact = ui.ctx().content_rect().height() < 800.0 || !self.wide_layout;
        ui.scope(|ui| {
            if compact {
                ui.spacing_mut().item_spacing.y = 6.0;
            }
            theme::card(ui)
                .inner_margin(if compact { 12 } else { 18 })
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    theme::title(ui, "Transfer progress");
                    if !self.downloading {
                        if ui
                            .add_enabled(
                                !self.downloading
                                    && !self.connecting
                                    && self.settings.selected.contains(&true),
                                theme::primary(
                                    ui,
                                    if self.settings.unfinished {
                                        "Resume download"
                                    } else {
                                        "Download selected"
                                    },
                                )
                                .min_size(egui::vec2(ui.available_width(), 40.0)),
                            )
                            .clicked()
                        {
                            self.download();
                        }
                    } else {
                        let pause_response = ui.add_enabled(
                            self.downloading && !stopped(&self.download_stop),
                            egui::Button::new(if stopped(&self.download_stop) {
                                "Pausing..."
                            } else {
                                "Pause download"
                            })
                            .min_size(egui::vec2(ui.available_width(), 36.0)),
                        );
                        #[cfg(test)]
                        {
                            self.pause_bounds = Some(pause_response.rect);
                        }
                        if pause_response.clicked() {
                            self.download_stop.store(true, Ordering::Relaxed);
                            self.phase = TransferPhase::Pausing;
                            self.status = "Pausing… saving your progress.".into();
                        }
                    }

                    let complete = self.phase == TransferPhase::Complete;
                    let value = progress_fraction(self.done, self.total, complete);
                    if compact {
                        theme::muted(
                            ui,
                            format!("{:.0}%  ·  {}", value * 100.0, self.phase.label()),
                        );
                    } else {
                        theme::progress_ring(
                            ui,
                            value,
                            &format!("{:.0}%", value * 100.0),
                            self.phase.label(),
                        );
                    }
                    theme::muted(ui, "Overall download");
                    progress_bar(
                        ui,
                        self.done,
                        self.total,
                        self.phase == TransferPhase::Complete,
                    );
                    ui.add_space(4.0);
                    theme::muted(ui, "Current file");
                    progress_bar(
                        ui,
                        self.file_done,
                        self.file_total,
                        self.phase == TransferPhase::Complete,
                    );
                    if self.speed > 0.0 {
                        ui.add_space(4.0);
                        theme::muted(
                            ui,
                            format!(
                                "{}/s  ·  about {}s left",
                                bytes(self.speed as u64),
                                (self.total.saturating_sub(self.done) as f64 / self.speed) as u64
                            ),
                        );
                    }
                    ui.add_space(5.0);
                    theme::muted(ui, &self.status);
                });
            ui.add_space(14.0);
            theme::card(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());

                theme::title(ui, "Safe to take a break");
                theme::muted(ui, "Resume in the same folder to keep your saved progress.");
                ui.add_space(5.0);
                if ui
                    .add_enabled(
                        PathBuf::from(&self.settings.destination).is_dir(),
                        egui::Button::new("Open download folder"),
                    )
                    .clicked()
                {
                    #[cfg(windows)]
                    {
                        let _ = std::process::Command::new("explorer.exe")
                            .arg(&self.settings.destination)
                            .spawn();
                    }
                }
            });
        });
    }
}

fn progress_bar(ui: &mut egui::Ui, done: u64, total: u64, complete: bool) {
    let colors = theme::palette(ui);
    let value = progress_fraction(done, total, complete);
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new(format!("{:.0}%", value * 100.0))
                .size(12.0)
                .strong(),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(
                egui::RichText::new(format!("{} / {}", bytes(done), bytes(total)))
                    .size(11.0)
                    .color(colors.muted),
            );
        });
    });
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 7.0), egui::Sense::hover());
    ui.painter().rect_filled(rect, 4, colors.line);
    if value > 0.0 {
        let fill =
            egui::Rect::from_min_size(rect.min, egui::vec2((rect.width() * value).max(7.0), 7.0));
        ui.painter().rect_filled(fill, 4, colors.accent);
    }
}
impl App {
    fn render(&mut self, ctx: &egui::Context) {
        self.events();
        self.update_ui(ctx);
        let colors = theme::Palette::new(ctx.theme() == egui::Theme::Dark);
        let compact_sidebar = ctx.content_rect().width() < 960.0;
        ctx.request_repaint_after(Duration::from_millis(100));
        egui::SidePanel::left("sidebar")
            .exact_width(if compact_sidebar { 72.0 } else { 195.0 })
            .show_separator_line(false)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(colors.surface)
                    .inner_margin(if compact_sidebar { 12 } else { 20 }),
            )
            .show(ctx, |ui| {
                ui.add_space(if compact_sidebar { 14.0 } else { 4.0 });
                ui.horizontal(|ui| {
                    theme::icon(ui, Icon::Grid, 24.0, colors.accent);
                    if !compact_sidebar {
                        ui.label(
                            egui::RichText::new("LAN Transfer")
                                .size(20.0)
                                .strong()
                                .color(colors.accent),
                        );
                    }
                });
                ui.add_space(8.0);
                if !compact_sidebar {
                    theme::muted(ui, "YOUR FILES. CONNECTED.");
                }
                ui.add_space(30.0);
                if theme::nav(ui, "Share files", Icon::Send, !self.receive_tab).clicked() {
                    self.receive_tab = false;
                    self.search.clear();
                    self.scroll_top = true;
                }
                if theme::nav(ui, "Receive files", Icon::Receive, self.receive_tab).clicked() {
                    self.receive_tab = true;
                    self.search.clear();
                    self.scroll_top = true;
                }
                if !compact_sidebar && ui.available_height() > 380.0 {
                    ui.add_space(30.0);
                    theme::muted(ui, "DIRECT TRANSFER");
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        theme::icon(ui, Icon::Link, 17.0, colors.muted);
                        theme::muted(ui, "Private sharing links");
                    });
                    ui.horizontal(|ui| {
                        theme::icon(ui, Icon::Shield, 17.0, colors.muted);
                        theme::muted(ui, "Encrypted with HTTPS");
                    });
                }
                ui.add_space(24.0);
                self.update_sidebar_ui(ui, compact_sidebar);
                if !compact_sidebar && ui.available_height() > 220.0 {
                    ui.add_space((ui.available_height() - 190.0).max(0.0));
                    egui::Frame::new()
                        .fill(colors.canvas)
                        .corner_radius(12)
                        .inner_margin(14)
                        .show(ui, |ui| {
                            theme::icon(ui, Icon::Folder, 24.0, colors.accent);
                            ui.label(egui::RichText::new("Always resumable").strong().size(13.0));
                            theme::muted(ui, "Your progress is saved in your download folder.");
                        });
                    ui.add_space(12.0);
                    theme::muted(ui, format!("LAN Transfer  /  v{}", updater::VERSION));
                }
            });
        egui::TopBottomPanel::top("topbar")
            .exact_height(76.0)
            .show_separator_line(false)
            .frame(
                egui::Frame::new()
                    .fill(colors.surface)
                    .inner_margin(egui::Margin::symmetric(
                        if compact_sidebar { 16 } else { 26 },
                        16,
                    )),
            )
            .show(ctx, |ui| {
                self.header_ui(ui);
            });
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(colors.canvas)
                    .inner_margin(if compact_sidebar { 16 } else { 26 }),
            )
            .show(ctx, |ui| {
                let wide = ui.available_width() >= 850.0;
                if wide != self.wide_layout {
                    self.scroll_top = true;
                    self.wide_layout = wide;
                }
                let mut scroll = egui::ScrollArea::vertical().id_salt("workspace");
                if self.scroll_top {
                    scroll = scroll.vertical_scroll_offset(0.0);
                    self.scroll_top = false;
                }
                let workspace = scroll.show(ui, |ui| {
                    let width = ui.available_width();
                    if wide {
                        let rail = 260.0;
                        let main = width - rail - 22.0;
                        ui.horizontal_top(|ui| {
                            ui.allocate_ui_with_layout(
                                egui::vec2(main, 0.0),
                                egui::Layout::top_down(egui::Align::Min),
                                |ui| {
                                    ui.set_width(main);
                                    if self.receive_tab {
                                        self.receive_ui(ui);
                                    } else {
                                        self.share_ui(ui);
                                    }
                                },
                            );
                            ui.add_space(12.0);
                            ui.allocate_ui_with_layout(
                                egui::vec2(rail, 0.0),
                                egui::Layout::top_down(egui::Align::Min),
                                |ui| {
                                    ui.set_width(rail);
                                    if ui.ctx().content_rect().height() >= 760.0 {
                                        ui.add_space(84.0);
                                    }
                                    if self.receive_tab {
                                        self.receive_rail(ui);
                                    } else {
                                        self.share_rail(ui);
                                    }
                                },
                            );
                        });
                    } else {
                        if self.receive_tab {
                            let active = self.downloading
                                || self.settings.unfinished
                                || self.phase == TransferPhase::Complete;
                            if active {
                                self.receive_rail(ui);
                                ui.add_space(14.0);
                                self.receive_ui(ui);
                            } else {
                                self.receive_ui(ui);
                                ui.add_space(14.0);
                                self.receive_rail(ui);
                            }
                        } else {
                            self.share_ui(ui);
                        }
                    }
                });
                #[cfg(test)]
                assert!(
                    workspace.content_size.x <= workspace.inner_rect.width() + 1.0,
                    "content {:?} exceeds {:?} on receive={} at {:?}",
                    workspace.content_size,
                    workspace.inner_rect,
                    self.receive_tab,
                    ctx.content_rect()
                );
                #[cfg(not(test))]
                let _ = workspace;
            });
        if self.ask_recheck {
            let modal = egui::Modal::new("confirm-share".into()).show(ctx, |ui| {
                ui.set_width((ctx.content_rect().width() - 64.0).min(480.0));
                theme::title(ui, "Have the selected files changed?");
                ui.add(egui::Label::new("Reuse saved checksums to start quickly, or recheck all selected files.").wrap());
                ui.small("New files and files whose size or modification time changed are always checksummed.");
                ui.vertical(|ui| {
                    if ui.button("No changes — reuse checksums").clicked() {
                        self.ask_recheck = false;
                        self.start_share(false);
                    }
                    if ui.button("Data changed — recheck all").clicked() {
                        self.ask_recheck = false;
                        self.start_share(true);
                    }
                    if ui.button("Cancel").clicked() {
                        self.ask_recheck = false;
                    }
                });
            });
            if modal.should_close() {
                self.ask_recheck = false;
            }
        }
    }
}
impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.render(ctx);
    }
    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.download_stop.store(true, Ordering::Relaxed);
        self.share_stop.store(true, Ordering::Relaxed);
        self.share = None;
        self.persist();
    }
}
fn main() -> eframe::Result {
    eframe::run_native(
        "LAN Transfer",
        eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_icon(egui::IconData {
                    rgba: include_bytes!("../assets/icon.rgba").to_vec(),
                    width: 256,
                    height: 256,
                })
                .with_inner_size([1280.0, 850.0])
                .with_min_inner_size([640.0, 480.0]),
            ..Default::default()
        },
        Box::new(|cc| Ok(Box::new(App::new(cc)))),
    )
}

#[cfg(test)]
mod ui_tests {
    use super::*;
    #[test]
    fn stable_update_event_opens_dialog_and_busy_transfers_block_restart() {
        let release: updater::Release = serde_json::from_value(serde_json::json!({
            "tag_name": "v2.1.0", "body": "New stable Windows release.",
            "draft": false, "prerelease": false, "assets": []
        }))
        .unwrap();
        let mut app = App::from_settings(Settings::default());
        app.update_checking = true;
        app.tx
            .send(Event::UpdateChecked(Ok(Some(release))))
            .unwrap();
        app.events();
        assert!(app.update_dialog);
        assert!(!app.update_checking);
        assert!(app.can_update());
        app.downloading = true;
        assert!(!app.can_update());
        app.downloading = false;
        app.preparing = true;
        assert!(!app.can_update());
        app.preparing = false;
        app.connecting = true;
        assert!(!app.can_update());
        for dark in [false, true] {
            let ctx = egui::Context::default();
            theme::install(&ctx);
            ctx.set_theme(if dark {
                egui::Theme::Dark
            } else {
                egui::Theme::Light
            });
            for size in [egui::vec2(640.0, 480.0), egui::vec2(1280.0, 850.0)] {
                let mut bounds = egui::Rect::NOTHING;
                let output = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                        ..Default::default()
                    },
                    |ctx| {
                        app.render(ctx);
                        bounds = ctx.used_rect();
                    },
                );
                assert!(!output.shapes.is_empty());
                assert!(
                    bounds.right() <= size.x + 1.0,
                    "Update dialog exceeds {size:?}: {:?}",
                    bounds
                );
                assert!(
                    bounds.bottom() <= size.y + 1.0,
                    "Update dialog exceeds {size:?}: {:?}",
                    bounds
                );
            }
        }
        app.tx
            .send(Event::UpdateChecked(Err("offline".into())))
            .unwrap();
        app.events();
        assert!(app.update_status.contains("offline"));
        assert!(!app.update_close);
    }
    #[test]
    fn old_settings_follow_system_and_overrides_survive_reload() {
        let settings: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(settings.appearance, theme::Appearance::System);
        for appearance in [
            theme::Appearance::System,
            theme::Appearance::Light,
            theme::Appearance::Dark,
        ] {
            let settings = Settings {
                appearance,
                ..Default::default()
            };
            let restored: Settings =
                serde_json::from_str(&serde_json::to_string(&settings).unwrap()).unwrap();
            assert_eq!(restored.appearance, appearance);
        }
    }
    #[test]
    fn progress_handles_empty_completion_and_clamps_invalid_counts() {
        assert_eq!(progress_fraction(0, 0, false), 0.0);
        assert_eq!(progress_fraction(0, 0, true), 1.0);
        assert_eq!(progress_fraction(50, 100, false), 0.5);
        assert_eq!(progress_fraction(200, 100, false), 1.0);
        assert_eq!(progress_fraction(u64::MAX / 2, u64::MAX, false), 0.5);
    }
    #[test]
    fn reopening_paused_job_retains_its_displayed_progress() {
        let settings = Settings {
            unfinished: true,
            progress: ProgressSnapshot {
                done: 942080,
                total: 8388608,
                file_done: 942080,
                file_total: 8388608,
            },
            ..Default::default()
        };
        let restored: Settings =
            serde_json::from_str(&serde_json::to_string(&settings).unwrap()).unwrap();
        let app = App::from_settings(restored);
        assert_eq!(app.phase, TransferPhase::Paused);
        assert_eq!(app.done, 942080);
        assert_eq!(app.file_done, 942080);
        assert_eq!(app.total, 8388608);
    }
    #[test]
    fn progress_geometry_is_finite_and_fits_the_rail_in_both_themes() {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        for appearance in [theme::Appearance::Light, theme::Appearance::Dark] {
            appearance.apply(&ctx);
            for (done, total, complete) in [
                (0, 0, false),
                (32, 100, false),
                (100, 100, true),
                (0, 0, true),
                (u64::MAX / 2, u64::MAX, false),
            ] {
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(260.0, 400.0),
                        )),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            ui.set_width(224.0);
                            theme::progress_ring(
                                ui,
                                progress_fraction(done, total, complete),
                                "32%",
                                "paused · progress saved",
                            );
                            progress_bar(ui, done, total, complete);
                            let bounds = ui.min_rect();
                            assert!(bounds.is_finite());
                            assert!(
                                bounds.right() <= 252.0,
                                "Progress overflowed the rail: {bounds:?}"
                            );
                            assert!(bounds.bottom() < 400.0);
                        });
                    },
                );
            }
        }
    }
    #[test]
    fn responsive_header_and_pages_stay_within_small_and_large_viewports() {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        for appearance in [theme::Appearance::Light, theme::Appearance::Dark] {
            appearance.apply(&ctx);
            for (width, height) in [
                (640.0, 480.0),
                (800.0, 600.0),
                (1097.0, 480.0),
                (1280.0, 650.0),
                (960.0, 540.0),
                (1200.0, 720.0),
                (1024.0, 720.0),
                (1280.0, 850.0),
                (1920.0, 1080.0),
            ] {
                let settings = Settings {
                    appearance,
                    peer_code: format!("https://127.0.0.1:12345#{}", "a".repeat(1500)),
                    selections: vec![PathBuf::from("Cargo.toml")],
                    files: vec![Item {
                        id: "a".repeat(64),
                        path: format!("{}.bin", "long-name-".repeat(25)),
                        size: 8 * 1024 * 1024,
                        sha256: "b".repeat(64),
                    }],
                    selected: vec![true],
                    ..Default::default()
                };
                let mut app = App::from_settings(settings);
                for receive in [false, true] {
                    app.receive_tab = receive;
                    for phase in [
                        TransferPhase::Idle,
                        TransferPhase::Downloading,
                        TransferPhase::Paused,
                        TransferPhase::Complete,
                    ] {
                        app.phase = phase;
                        app.downloading = phase == TransferPhase::Downloading;
                        app.settings.unfinished = phase == TransferPhase::Paused;
                        app.done = 4 * 1024 * 1024;
                        app.total = 8 * 1024 * 1024;
                        app.speed = 10_000_000.0;
                        app.file_done = app.done;
                        app.file_total = app.total;
                        let mut bounds = egui::Rect::NOTHING;
                        app.pause_bounds = None;
                        let _ = ctx.run(
                            egui::RawInput {
                                screen_rect: Some(egui::Rect::from_min_size(
                                    egui::Pos2::ZERO,
                                    egui::vec2(width, height),
                                )),
                                ..Default::default()
                            },
                            |ctx| {
                                app.render(ctx);
                                bounds = ctx.used_rect();
                            },
                        );
                        assert!(
                            bounds.is_finite(),
                            "Non-finite {width}x{height}, receive={receive}, {phase:?}: {bounds:?}"
                        );
                        assert!(
                            bounds.right() <= width + 1.0,
                            "Page overflow: {width}x{height}, receive={receive}, {phase:?}: {bounds:?}"
                        );
                        if receive && phase == TransferPhase::Downloading {
                            assert!(
                                app.pause_bounds.unwrap().bottom() <= height,
                                "Pause button offscreen at {width}x{height}: {:?}",
                                app.pause_bounds
                            );
                        }
                    }
                }
            }
        }
    }
}
