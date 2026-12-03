use std::collections::HashSet;
use std::path::PathBuf;
use std::time::Instant;

use eframe::egui;

use crate::core::worker::{
    spawn_job, BatchMode, BatchStatus, JobRequest, LogLevel, WorkerEvent, WorkerHandle,
};
use crate::core::{format_bytes, ImageInfo, ProgressUpdate, TreeNode};

use super::{
    batch_tab, explorer_tab, pack_tab, COLOR_ERROR, COLOR_SUCCESS, COLOR_WARNING, TEXT_MUTED,
    XBOX_BORDER, XBOX_CARD, XBOX_GREEN, XBOX_GREEN_BRIGHT, XBOX_PANEL,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActiveTab {
    Explorer,
    Pack,
    Batch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PackMode {
    FolderToXiso,
    IsoToCleanXiso,
}

#[derive(Clone, Debug)]
pub struct BatchItem {
    pub path: PathBuf,
    pub size_bytes: u64,
    pub status: BatchStatus,
}

#[derive(Clone, Debug)]
pub struct LogEntry {
    pub level: LogLevel,
    pub message: String,
}

pub struct XisoApp {
    pub active_tab: ActiveTab,

    // Worker & Progress
    pub worker: Option<WorkerHandle>,
    pub progress: ProgressUpdate,
    pub job_started_at: Option<Instant>,
    pub last_speed_mb_s: f64,
    pub last_finish_ok: Option<bool>,
    pub last_finish_msg: String,
    pub last_open_path: Option<PathBuf>,

    // Logs
    pub show_logs: bool,
    pub logs: Vec<LogEntry>,

    // Tab 1: Explorer / Extract
    pub explorer_iso_path: String,
    pub explorer_dest_dir: String,
    pub explorer_create_subfolder: bool,
    pub explorer_skip_system_update: bool,
    pub explorer_overwrite: bool,
    pub explorer_search: String,
    pub loaded_info: Option<ImageInfo>,
    pub loaded_tree: Vec<TreeNode>,
    pub selected_paths: HashSet<String>,

    // Tab 2: Pack / Convert
    pub pack_mode: PackMode,
    pub pack_source_dir: String,
    pub pack_source_iso: String,
    pub pack_output_iso: String,
    pub pack_skip_system_update: bool,

    // Tab 3: Batch Queue
    pub batch_items: Vec<BatchItem>,
    pub batch_mode: BatchMode,
    pub batch_dest_dir: String,
    pub batch_skip_system_update: bool,
    pub batch_create_subfolder: bool,
}

impl XisoApp {
    pub fn new() -> Self {
        let mut app = Self {
            active_tab: ActiveTab::Explorer,
            worker: None,
            progress: ProgressUpdate::default(),
            job_started_at: None,
            last_speed_mb_s: 0.0,
            last_finish_ok: None,
            last_finish_msg: String::new(),
            last_open_path: None,
            show_logs: false,
            logs: Vec::new(),

            explorer_iso_path: String::new(),
            explorer_dest_dir: String::new(),
            explorer_create_subfolder: true,
            explorer_skip_system_update: true,
            explorer_overwrite: true,
            explorer_search: String::new(),
            loaded_info: None,
            loaded_tree: Vec::new(),
            selected_paths: HashSet::new(),

            pack_mode: PackMode::FolderToXiso,
            pack_source_dir: String::new(),
            pack_source_iso: String::new(),
            pack_output_iso: String::new(),
            pack_skip_system_update: true,

            batch_items: Vec::new(),
            batch_mode: BatchMode::ExtractToFolder,
            batch_dest_dir: String::new(),
            batch_skip_system_update: true,
            batch_create_subfolder: true,
        };
        app.push_log(
            LogLevel::Info,
            "Pronto. Arraste uma ISO ou selecione um arquivo para começar.".to_string(),
        );
        app
    }

    pub fn is_busy(&self) -> bool {
        self.worker.is_some()
    }

    pub fn push_log(&mut self, level: LogLevel, message: String) {
        self.logs.push(LogEntry { level, message });
        if self.logs.len() > 300 {
            let drain = self.logs.len() - 300;
            self.logs.drain(0..drain);
        }
    }

    pub fn start_job(&mut self, ctx: &egui::Context, job: JobRequest) {
        if self.is_busy() {
            return;
        }
        self.progress = ProgressUpdate::default();
        self.job_started_at = Some(Instant::now());
        self.last_speed_mb_s = 0.0;
        self.last_finish_ok = None;
        self.last_finish_msg.clear();
        self.last_open_path = None;
        self.worker = Some(spawn_job(ctx.clone(), job));
    }

    pub fn load_iso_for_explorer(&mut self, ctx: &egui::Context, path: PathBuf) {
        self.explorer_iso_path = path.display().to_string();
        if self.explorer_dest_dir.trim().is_empty() {
            if let Some(parent) = path.parent() {
                self.explorer_dest_dir = parent.display().to_string();
            }
        }
        self.loaded_info = None;
        self.loaded_tree.clear();
        self.selected_paths.clear();
        self.start_job(ctx, JobRequest::Inspect { iso_path: path });
    }

    pub fn add_batch_files(&mut self, paths: Vec<PathBuf>) {
        for path in paths {
            if !path.is_file() {
                continue;
            }
            if self.batch_items.iter().any(|item| item.path == path) {
                continue;
            }
            if self.batch_dest_dir.trim().is_empty() {
                if let Some(parent) = path.parent() {
                    self.batch_dest_dir = parent.display().to_string();
                }
            }
            let size_bytes = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            self.batch_items.push(BatchItem {
                path,
                size_bytes,
                status: BatchStatus::Pending,
            });
        }
    }

    fn poll_worker(&mut self) {
        let mut finished = false;
        let mut events = Vec::new();
        if let Some(worker) = &self.worker {
            while let Ok(ev) = worker.rx.try_recv() {
                events.push(ev);
            }
        }

        for ev in events {
            match ev {
                WorkerEvent::Inspected(res) => match res {
                    Ok((info, tree)) => {
                        self.loaded_info = Some(info);
                        self.loaded_tree = tree;
                        self.selected_paths.clear();
                    }
                    Err(_) => {
                        self.loaded_info = None;
                        self.loaded_tree.clear();
                    }
                },
                WorkerEvent::Progress(prog) => {
                    if let Some(started) = self.job_started_at {
                        let secs = started.elapsed().as_secs_f64();
                        if secs > 0.15 {
                            self.last_speed_mb_s =
                                (prog.bytes_done as f64) / (1024.0 * 1024.0) / secs;
                        }
                    }
                    self.progress = prog;
                }
                WorkerEvent::BatchItemState { index, state } => {
                    if let Some(item) = self.batch_items.get_mut(index) {
                        item.status = state;
                    }
                }
                WorkerEvent::Log(level, msg) => {
                    self.push_log(level, msg);
                }
                WorkerEvent::Finished {
                    ok,
                    message,
                    open_path,
                } => {
                    self.last_finish_ok = Some(ok);
                    self.last_finish_msg = message;
                    self.last_open_path = open_path;
                    finished = true;
                }
            }
        }

        if finished {
            self.worker = None;
            self.job_started_at = None;
        }
    }

    fn handle_dropped_files(&mut self, ctx: &egui::Context) {
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        if dropped.is_empty() || self.is_busy() {
            return;
        }

        let paths: Vec<PathBuf> = dropped.into_iter().map(|f| f.path().to_path_buf()).collect();
        if paths.is_empty() {
            return;
        }

        if paths.len() == 1 {
            let p = &paths[0];
            if p.is_dir() {
                self.active_tab = ActiveTab::Pack;
                self.pack_mode = PackMode::FolderToXiso;
                pack_tab::set_source_dir(self, p.clone());
                self.push_log(
                    LogLevel::Info,
                    format!("Pasta adicionada via arrastar e soltar: '{}'", p.display()),
                );
                return;
            }
            if p.is_file() {
                match self.active_tab {
                    ActiveTab::Explorer => {
                        self.load_iso_for_explorer(ctx, p.clone());
                    }
                    ActiveTab::Pack => {
                        self.pack_mode = PackMode::IsoToCleanXiso;
                        pack_tab::set_source_iso(self, p.clone());
                    }
                    ActiveTab::Batch => {
                        self.add_batch_files(paths);
                    }
                }
                return;
            }
        }

        let files: Vec<PathBuf> = paths.into_iter().filter(|p| p.is_file()).collect();
        if !files.is_empty() {
            let count = files.len();
            self.active_tab = ActiveTab::Batch;
            self.add_batch_files(files);
            self.push_log(
                LogLevel::Info,
                format!("{count} imagem(ns) adicionada(s) à Fila em Lote."),
            );
        }
    }

    fn draw_top_bar(&mut self, ui: &mut egui::Ui) {
        egui::Panel::top("top_bar")
            .frame(
                egui::Frame::new()
                    .fill(XBOX_PANEL)
                    .stroke(egui::Stroke::new(1.0, XBOX_BORDER))
                    .inner_margin(egui::Margin::symmetric(16, 10)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new("XISO XBOX")
                            .size(18.0)
                            .strong()
                            .color(XBOX_GREEN_BRIGHT),
                    );
                    ui.label(
                        egui::RichText::new("Extrator • Explorador • Criador XDVDFS")
                            .size(12.5)
                            .color(TEXT_MUTED),
                    );

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if self.is_busy() {
                            ui.label(
                                egui::RichText::new("● Processando...")
                                    .color(COLOR_WARNING)
                                    .strong(),
                            );
                        } else {
                            ui.label(
                                egui::RichText::new("Pronto")
                                    .color(COLOR_SUCCESS)
                                    .size(12.0),
                            );
                        }
                    });
                });

                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    self.tab_button(ui, ActiveTab::Explorer, "Extrair e Explorar");
                    self.tab_button(ui, ActiveTab::Pack, "Criar / Converter XISO");
                    let batch_label = if self.batch_items.is_empty() {
                        "Fila em Lote".to_string()
                    } else {
                        format!("Fila em Lote ({})", self.batch_items.len())
                    };
                    self.tab_button(ui, ActiveTab::Batch, &batch_label);
                });
            });
    }

    fn tab_button(&mut self, ui: &mut egui::Ui, tab: ActiveTab, label: &str) {
        let selected = self.active_tab == tab;
        let fill = if selected { XBOX_GREEN } else { XBOX_CARD };
        let stroke = if selected {
            egui::Stroke::new(1.0, XBOX_GREEN_BRIGHT)
        } else {
            egui::Stroke::new(1.0, XBOX_BORDER)
        };
        let text_color = if selected {
            egui::Color32::WHITE
        } else {
            egui::Color32::from_rgb(220, 224, 230)
        };

        let btn = egui::Button::new(egui::RichText::new(label).color(text_color).strong())
            .fill(fill)
            .stroke(stroke);

        if ui.add(btn).clicked() {
            self.active_tab = tab;
        }
    }

    fn draw_bottom_bar(&mut self, ui: &mut egui::Ui) {
        egui::Panel::bottom("bottom_bar")
            .frame(
                egui::Frame::new()
                    .fill(XBOX_PANEL)
                    .stroke(egui::Stroke::new(1.0, XBOX_BORDER))
                    .inner_margin(egui::Margin::symmetric(16, 10)),
            )
            .show(ui, |ui| {
                let busy = self.is_busy();
                let total = self.progress.bytes_total;
                let done = self.progress.bytes_done;
                let frac = if total > 0 {
                    (done as f32 / total as f32).clamp(0.0, 1.0)
                } else if !busy && self.last_finish_ok == Some(true) {
                    1.0
                } else {
                    0.0
                };

                ui.horizontal(|ui| {
                    let phase_text = if busy {
                        if self.progress.phase.is_empty() {
                            "Processando...".to_string()
                        } else {
                            self.progress.phase.clone()
                        }
                    } else if !self.last_finish_msg.is_empty() {
                        self.last_finish_msg.clone()
                    } else {
                        "Aguardando ação.".to_string()
                    };

                    let phase_color = if busy {
                        egui::Color32::WHITE
                    } else {
                        match self.last_finish_ok {
                            Some(true) => COLOR_SUCCESS,
                            Some(false) => COLOR_ERROR,
                            None => TEXT_MUTED,
                        }
                    };

                    ui.label(egui::RichText::new(phase_text).color(phase_color).strong());

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let log_label = if self.show_logs {
                            format!("Ocultar log ({})", self.logs.len())
                        } else {
                            format!("Mostrar log ({})", self.logs.len())
                        };
                        if ui.button(log_label).clicked() {
                            self.show_logs = !self.show_logs;
                        }

                        if busy {
                            let cancel_btn = egui::Button::new(
                                egui::RichText::new("Cancelar").color(egui::Color32::WHITE),
                            )
                            .fill(egui::Color32::from_rgb(165, 42, 42));
                            if ui.add(cancel_btn).clicked() {
                                if let Some(w) = &self.worker {
                                    w.cancel();
                                    self.push_log(
                                        LogLevel::Warning,
                                        "Solicitação de cancelamento enviada...".to_string(),
                                    );
                                }
                            }
                        } else if let Some(path) = &self.last_open_path {
                            if path.exists() && ui.button("Abrir pasta de destino").clicked() {
                                let _ = std::process::Command::new("explorer").arg(path).spawn();
                            }
                        }
                    });
                });

                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let bar_text = if total > 0 {
                        let speed_str = if busy && self.last_speed_mb_s > 0.01 {
                            format!(" • {:.1} MB/s", self.last_speed_mb_s)
                        } else {
                            String::new()
                        };
                        format!(
                            "{:.1}% ({} / {}){}",
                            frac * 100.0,
                            format_bytes(done),
                            format_bytes(total),
                            speed_str
                        )
                    } else if busy {
                        "Processando...".to_string()
                    } else {
                        "0%".to_string()
                    };

                    ui.add(
                        egui::ProgressBar::new(frac)
                            .text(bar_text)
                            .fill(XBOX_GREEN),
                    );
                });

                if busy && !self.progress.current_file.is_empty() {
                    ui.label(
                        egui::RichText::new(format!("Arquivo: {}", self.progress.current_file))
                            .size(11.5)
                            .color(TEXT_MUTED),
                    );
                }

                if self.show_logs {
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new("Log de atividades").strong());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("Limpar log").clicked() {
                                self.logs.clear();
                            }
                        });
                    });
                    egui::ScrollArea::vertical()
                        .id_salt("log_scroll")
                        .max_height(130.0)
                        .stick_to_bottom(true)
                        .show(ui, |ui| {
                            for entry in &self.logs {
                                let color = match entry.level {
                                    LogLevel::Info => TEXT_MUTED,
                                    LogLevel::Success => COLOR_SUCCESS,
                                    LogLevel::Warning => COLOR_WARNING,
                                    LogLevel::Error => COLOR_ERROR,
                                };
                                ui.label(egui::RichText::new(&entry.message).color(color).size(12.0));
                            }
                        });
                }
            });
    }
}

impl Default for XisoApp {
    fn default() -> Self {
        Self::new()
    }
}

impl eframe::App for XisoApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.poll_worker();
        let ctx = ui.ctx().clone();
        self.handle_dropped_files(&ctx);

        self.draw_top_bar(ui);
        self.draw_bottom_bar(ui);

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(super::XBOX_BG)
                    .inner_margin(egui::Margin::same(16)),
            )
            .show(ui, |ui| match self.active_tab {
                ActiveTab::Explorer => explorer_tab::show(self, ui),
                ActiveTab::Pack => pack_tab::show(self, ui),
                ActiveTab::Batch => batch_tab::show(self, ui),
            });
    }
}
