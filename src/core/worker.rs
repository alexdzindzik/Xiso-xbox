use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread;

use eframe::egui;

use super::builder::{convert_iso_to_xiso, pack_folder_to_xiso};
use super::explorer::{extract_image, inspect_image, sanitize_folder_name};
use super::{format_bytes, ExtractOptions, ImageInfo, PackOptions, ProgressUpdate, TreeNode};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogLevel {
    Info,
    Success,
    Warning,
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BatchStatus {
    Pending,
    Running,
    Done(String),
    Failed(String),
}

impl BatchStatus {
    pub fn label(&self) -> String {
        match self {
            Self::Pending => "Aguardando".to_string(),
            Self::Running => "Processando...".to_string(),
            Self::Done(msg) => format!("Concluído ({msg})"),
            Self::Failed(err) => format!("Erro: {err}"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BatchMode {
    ExtractToFolder,
    ConvertToXiso,
}

#[derive(Clone, Debug)]
pub enum JobRequest {
    Inspect {
        iso_path: PathBuf,
    },
    Extract {
        iso_path: PathBuf,
        dest_dir: PathBuf,
        selected_paths: Option<HashSet<String>>,
        options: ExtractOptions,
    },
    PackFolder {
        source_dir: PathBuf,
        output_iso: PathBuf,
        options: PackOptions,
    },
    ConvertIso {
        source_iso: PathBuf,
        output_iso: PathBuf,
        options: PackOptions,
    },
    Batch {
        items: Vec<PathBuf>,
        dest_dir: PathBuf,
        mode: BatchMode,
        skip_system_update: bool,
        create_subfolder: bool,
    },
}

#[derive(Debug)]
pub enum WorkerEvent {
    Inspected(Result<(ImageInfo, Vec<TreeNode>), String>),
    Progress(ProgressUpdate),
    BatchItemState {
        index: usize,
        state: BatchStatus,
    },
    Log(LogLevel, String),
    Finished {
        ok: bool,
        message: String,
        open_path: Option<PathBuf>,
    },
}

pub struct WorkerHandle {
    pub rx: Receiver<WorkerEvent>,
    pub cancel: Arc<AtomicBool>,
}

impl WorkerHandle {
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

pub fn spawn_job(ctx: egui::Context, job: JobRequest) -> WorkerHandle {
    let (tx, rx) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let cancel_worker = Arc::clone(&cancel);

    thread::spawn(move || {
        run_job(ctx, tx, cancel_worker, job);
    });

    WorkerHandle { rx, cancel }
}

fn send(ctx: &egui::Context, tx: &Sender<WorkerEvent>, ev: WorkerEvent) {
    let _ = tx.send(ev);
    ctx.request_repaint();
}

fn run_job(
    ctx: egui::Context,
    tx: Sender<WorkerEvent>,
    cancel: Arc<AtomicBool>,
    job: JobRequest,
) {
    match job {
        JobRequest::Inspect { iso_path } => {
            send(
                &ctx,
                &tx,
                WorkerEvent::Log(
                    LogLevel::Info,
                    format!("Analisando imagem '{}'...", iso_path.display()),
                ),
            );
            let res = inspect_image(&iso_path);
            match &res {
                Ok((info, _)) => {
                    send(
                        &ctx,
                        &tx,
                        WorkerEvent::Log(
                            LogLevel::Success,
                            format!(
                                "Imagem carregada: {} | {} arquivos, {} pastas ({})",
                                info.format.label(),
                                info.file_count,
                                info.dir_count,
                                format_bytes(info.content_size_bytes)
                            ),
                        ),
                    );
                    send(
                        &ctx,
                        &tx,
                        WorkerEvent::Inspected(res),
                    );
                    send(
                        &ctx,
                        &tx,
                        WorkerEvent::Finished {
                            ok: true,
                            message: "Imagem analisada com sucesso.".to_string(),
                            open_path: None,
                        },
                    );
                }
                Err(err) => {
                    send(&ctx, &tx, WorkerEvent::Log(LogLevel::Error, err.clone()));
                    send(&ctx, &tx, WorkerEvent::Inspected(Err(err.clone())));
                    send(
                        &ctx,
                        &tx,
                        WorkerEvent::Finished {
                            ok: false,
                            message: err.clone(),
                            open_path: None,
                        },
                    );
                }
            }
        }
        JobRequest::Extract {
            iso_path,
            dest_dir,
            selected_paths,
            options,
        } => {
            send(
                &ctx,
                &tx,
                WorkerEvent::Log(
                    LogLevel::Info,
                    format!(
                        "Iniciando extração de '{}' para '{}'",
                        iso_path.display(),
                        dest_dir.display()
                    ),
                ),
            );
            let mut cb = |progress: ProgressUpdate| {
                send(&ctx, &tx, WorkerEvent::Progress(progress));
            };
            match extract_image(
                &iso_path,
                &dest_dir,
                selected_paths.as_ref(),
                &options,
                &cancel,
                &mut cb,
            ) {
                Ok(summary) => {
                    let msg = format!(
                        "Extração concluída: {} arquivo(s) ({}) em '{}'.",
                        summary.files_extracted,
                        format_bytes(summary.bytes_written),
                        summary.dest_root.display()
                    );
                    send(&ctx, &tx, WorkerEvent::Log(LogLevel::Success, msg.clone()));
                    send(
                        &ctx,
                        &tx,
                        WorkerEvent::Finished {
                            ok: true,
                            message: msg,
                            open_path: Some(summary.dest_root),
                        },
                    );
                }
                Err(err) => {
                    let level = if cancel.load(Ordering::Relaxed) {
                        LogLevel::Warning
                    } else {
                        LogLevel::Error
                    };
                    send(&ctx, &tx, WorkerEvent::Log(level, err.clone()));
                    send(
                        &ctx,
                        &tx,
                        WorkerEvent::Finished {
                            ok: false,
                            message: err,
                            open_path: None,
                        },
                    );
                }
            }
        }
        JobRequest::PackFolder {
            source_dir,
            output_iso,
            options,
        } => {
            send(
                &ctx,
                &tx,
                WorkerEvent::Log(
                    LogLevel::Info,
                    format!(
                        "Empacotando '{}' para '{}'...",
                        source_dir.display(),
                        output_iso.display()
                    ),
                ),
            );
            let mut cb = |progress: ProgressUpdate| {
                send(&ctx, &tx, WorkerEvent::Progress(progress));
            };
            match pack_folder_to_xiso(&source_dir, &output_iso, &options, &cancel, &mut cb) {
                Ok(summary) => {
                    let msg = format!(
                        "XISO criada com sucesso: '{}' ({}, {} arquivos).",
                        summary.output_iso.display(),
                        format_bytes(summary.output_size_bytes),
                        summary.files_packed
                    );
                    send(&ctx, &tx, WorkerEvent::Log(LogLevel::Success, msg.clone()));
                    let parent = summary.output_iso.parent().map(|p| p.to_path_buf());
                    send(
                        &ctx,
                        &tx,
                        WorkerEvent::Finished {
                            ok: true,
                            message: msg,
                            open_path: parent,
                        },
                    );
                }
                Err(err) => {
                    let level = if cancel.load(Ordering::Relaxed) {
                        LogLevel::Warning
                    } else {
                        LogLevel::Error
                    };
                    send(&ctx, &tx, WorkerEvent::Log(level, err.clone()));
                    send(
                        &ctx,
                        &tx,
                        WorkerEvent::Finished {
                            ok: false,
                            message: err,
                            open_path: None,
                        },
                    );
                }
            }
        }
        JobRequest::ConvertIso {
            source_iso,
            output_iso,
            options,
        } => {
            send(
                &ctx,
                &tx,
                WorkerEvent::Log(
                    LogLevel::Info,
                    format!(
                        "Convertendo '{}' para XISO limpa '{}'...",
                        source_iso.display(),
                        output_iso.display()
                    ),
                ),
            );
            let mut cb = |progress: ProgressUpdate| {
                send(&ctx, &tx, WorkerEvent::Progress(progress));
            };
            match convert_iso_to_xiso(&source_iso, &output_iso, &options, &cancel, &mut cb) {
                Ok(summary) => {
                    let msg = format!(
                        "XISO limpa gerada: '{}' ({}, {} arquivos).",
                        summary.output_iso.display(),
                        format_bytes(summary.output_size_bytes),
                        summary.files_packed
                    );
                    send(&ctx, &tx, WorkerEvent::Log(LogLevel::Success, msg.clone()));
                    let parent = summary.output_iso.parent().map(|p| p.to_path_buf());
                    send(
                        &ctx,
                        &tx,
                        WorkerEvent::Finished {
                            ok: true,
                            message: msg,
                            open_path: parent,
                        },
                    );
                }
                Err(err) => {
                    let level = if cancel.load(Ordering::Relaxed) {
                        LogLevel::Warning
                    } else {
                        LogLevel::Error
                    };
                    send(&ctx, &tx, WorkerEvent::Log(level, err.clone()));
                    send(
                        &ctx,
                        &tx,
                        WorkerEvent::Finished {
                            ok: false,
                            message: err,
                            open_path: None,
                        },
                    );
                }
            }
        }
        JobRequest::Batch {
            items,
            dest_dir,
            mode,
            skip_system_update,
            create_subfolder,
        } => {
            let total = items.len();
            let mut ok_count = 0usize;
            let mut fail_count = 0usize;

            send(
                &ctx,
                &tx,
                WorkerEvent::Log(
                    LogLevel::Info,
                    format!("Iniciando lote com {total} imagem(ns)..."),
                ),
            );

            for (idx, iso_path) in items.iter().enumerate() {
                if cancel.load(Ordering::Relaxed) {
                    send(
                        &ctx,
                        &tx,
                        WorkerEvent::Log(
                            LogLevel::Warning,
                            "Fila em lote cancelada pelo usuário.".to_string(),
                        ),
                    );
                    break;
                }

                send(
                    &ctx,
                    &tx,
                    WorkerEvent::BatchItemState {
                        index: idx,
                        state: BatchStatus::Running,
                    },
                );

                let mut cb = |mut progress: ProgressUpdate| {
                    progress.phase = format!("Item {}/{total} — {}", idx + 1, progress.phase);
                    send(&ctx, &tx, WorkerEvent::Progress(progress));
                };

                match mode {
                    BatchMode::ExtractToFolder => {
                        let opts = ExtractOptions {
                            create_subfolder,
                            skip_system_update,
                            overwrite: true,
                        };
                        match extract_image(iso_path, &dest_dir, None, &opts, &cancel, &mut cb) {
                            Ok(summary) => {
                                ok_count += 1;
                                let note = format_bytes(summary.bytes_written);
                                send(
                                    &ctx,
                                    &tx,
                                    WorkerEvent::BatchItemState {
                                        index: idx,
                                        state: BatchStatus::Done(note),
                                    },
                                );
                                send(
                                    &ctx,
                                    &tx,
                                    WorkerEvent::Log(
                                        LogLevel::Success,
                                        format!(
                                            "[{}/{total}] Extraída: '{}'",
                                            idx + 1,
                                            iso_path.display()
                                        ),
                                    ),
                                );
                            }
                            Err(err) => {
                                fail_count += 1;
                                send(
                                    &ctx,
                                    &tx,
                                    WorkerEvent::BatchItemState {
                                        index: idx,
                                        state: BatchStatus::Failed(err.clone()),
                                    },
                                );
                                send(
                                    &ctx,
                                    &tx,
                                    WorkerEvent::Log(
                                        LogLevel::Error,
                                        format!(
                                            "[{}/{total}] Falha em '{}': {err}",
                                            idx + 1,
                                            iso_path.display()
                                        ),
                                    ),
                                );
                            }
                        }
                    }
                    BatchMode::ConvertToXiso => {
                        let stem = iso_path
                            .file_stem()
                            .and_then(|s| s.to_str())
                            .unwrap_or("imagem");
                        let out_name = format!("{}.xiso.iso", sanitize_folder_name(stem));
                        let out_iso = dest_dir.join(out_name);
                        let opts = PackOptions { skip_system_update };

                        match convert_iso_to_xiso(iso_path, &out_iso, &opts, &cancel, &mut cb) {
                            Ok(summary) => {
                                ok_count += 1;
                                let note = format_bytes(summary.output_size_bytes);
                                send(
                                    &ctx,
                                    &tx,
                                    WorkerEvent::BatchItemState {
                                        index: idx,
                                        state: BatchStatus::Done(note),
                                    },
                                );
                                send(
                                    &ctx,
                                    &tx,
                                    WorkerEvent::Log(
                                        LogLevel::Success,
                                        format!(
                                            "[{}/{total}] Convertida: '{}'",
                                            idx + 1,
                                            out_iso.display()
                                        ),
                                    ),
                                );
                            }
                            Err(err) => {
                                fail_count += 1;
                                send(
                                    &ctx,
                                    &tx,
                                    WorkerEvent::BatchItemState {
                                        index: idx,
                                        state: BatchStatus::Failed(err.clone()),
                                    },
                                );
                                send(
                                    &ctx,
                                    &tx,
                                    WorkerEvent::Log(
                                        LogLevel::Error,
                                        format!(
                                            "[{}/{total}] Falha em '{}': {err}",
                                            idx + 1,
                                            iso_path.display()
                                        ),
                                    ),
                                );
                            }
                        }
                    }
                }
            }

            let cancelled = cancel.load(Ordering::Relaxed);
            let msg = if cancelled {
                format!(
                    "Lote cancelado. Concluídos: {ok_count}/{total}, erros: {fail_count}."
                )
            } else {
                format!(
                    "Lote finalizado: {ok_count}/{total} concluído(s), {fail_count} erro(s)."
                )
            };
            send(
                &ctx,
                &tx,
                WorkerEvent::Finished {
                    ok: !cancelled && fail_count == 0,
                    message: msg,
                    open_path: Some(dest_dir),
                },
            );
        }
    }
}
