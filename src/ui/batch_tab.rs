use std::path::PathBuf;

use eframe::egui;

use crate::core::format_bytes;
use crate::core::worker::{BatchMode, BatchStatus, JobRequest};

use super::app::XisoApp;
use super::{
    accent_button, card_frame, COLOR_ERROR, COLOR_SUCCESS, COLOR_WARNING, TEXT_MUTED,
};

pub fn show(app: &mut XisoApp, ui: &mut egui::Ui) {
    let busy = app.is_busy();
    let ctx = ui.ctx().clone();

    card_frame().show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Fila de imagens").strong().size(13.5));

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled(!busy && !app.batch_items.is_empty(), egui::Button::new("Limpar fila"))
                    .clicked()
                {
                    app.batch_items.clear();
                }

                if ui
                    .add_enabled(
                        !busy
                            && app
                                .batch_items
                                .iter()
                                .any(|i| matches!(i.status, BatchStatus::Done(_))),
                        egui::Button::new("Remover concluídos"),
                    )
                    .clicked()
                {
                    app.batch_items
                        .retain(|i| !matches!(i.status, BatchStatus::Done(_)));
                }

                if ui
                    .add_enabled(!busy, egui::Button::new("Adicionar ISOs..."))
                    .clicked()
                {
                    if let Some(files) = rfd::FileDialog::new()
                        .add_filter("Imagens Xbox ISO", &["iso", "xiso"])
                        .add_filter("Todos os arquivos", &["*"])
                        .pick_files()
                    {
                        app.add_batch_files(files);
                    }
                }
            });
        });

        ui.label(
            egui::RichText::new("Dica: você pode arrastar vários arquivos .iso / .xiso direto para esta janela.")
                .size(11.5)
                .color(TEXT_MUTED),
        );

        ui.separator();

        let avail_h = (ui.available_height() - 160.0).max(160.0);
        let mut remove_idx = None;

        egui::ScrollArea::vertical()
            .id_salt("batch_list_scroll")
            .max_height(avail_h)
            .min_scrolled_height(avail_h)
            .show(ui, |ui| {
                if app.batch_items.is_empty() {
                    ui.vertical_centered(|ui| {
                        ui.add_space(40.0);
                        ui.label(
                            egui::RichText::new("A fila está vazia.")
                                .color(TEXT_MUTED)
                                .size(13.0),
                        );
                    });
                } else {
                    for (idx, item) in app.batch_items.iter().enumerate() {
                        ui.horizontal(|ui| {
                            let name = item
                                .path
                                .file_name()
                                .and_then(|s| s.to_str())
                                .unwrap_or("arquivo.iso");
                            ui.label(egui::RichText::new(name).strong());
                            ui.label(
                                egui::RichText::new(format!("({})", format_bytes(item.size_bytes)))
                                    .size(11.5)
                                    .color(TEXT_MUTED),
                            );

                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if !busy && ui.small_button("Remover").clicked() {
                                        remove_idx = Some(idx);
                                    }
                                    let status_color = match &item.status {
                                        BatchStatus::Pending => TEXT_MUTED,
                                        BatchStatus::Running => COLOR_WARNING,
                                        BatchStatus::Done(_) => COLOR_SUCCESS,
                                        BatchStatus::Failed(_) => COLOR_ERROR,
                                    };
                                    ui.label(
                                        egui::RichText::new(item.status.label())
                                            .color(status_color)
                                            .size(12.0),
                                    );
                                },
                            );
                        });
                        ui.separator();
                    }
                }
            });

        if let Some(idx) = remove_idx {
            app.batch_items.remove(idx);
        }
    });

    ui.add_space(10.0);

    card_frame().show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Operação:").strong());
            ui.add_enabled(
                !busy,
                egui::RadioButton::new(
                    app.batch_mode == BatchMode::ExtractToFolder,
                    "Extrair todas para pasta",
                ),
            )
            .clicked()
            .then(|| app.batch_mode = BatchMode::ExtractToFolder);

            ui.add_enabled(
                !busy,
                egui::RadioButton::new(
                    app.batch_mode == BatchMode::ConvertToXiso,
                    "Converter todas para XISO limpa",
                ),
            )
            .clicked()
            .then(|| app.batch_mode = BatchMode::ConvertToXiso);
        });

        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Pasta de destino:").strong());
            let edit = egui::TextEdit::singleline(&mut app.batch_dest_dir)
                .hint_text("Escolha a pasta de saída para os itens da fila...")
                .desired_width(ui.available_width() - 170.0);
            ui.add_enabled(!busy, edit);

            if ui
                .add_enabled(!busy, egui::Button::new("Escolher pasta..."))
                .clicked()
            {
                if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                    app.batch_dest_dir = dir.display().to_string();
                }
            }
        });

        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.add_enabled(
                !busy,
                egui::Checkbox::new(
                    &mut app.batch_skip_system_update,
                    "Ignorar pasta $SystemUpdate",
                ),
            );
            if app.batch_mode == BatchMode::ExtractToFolder {
                ui.add_enabled(
                    !busy,
                    egui::Checkbox::new(
                        &mut app.batch_create_subfolder,
                        "Criar subpasta por ISO",
                    ),
                );
            }
        });

        ui.add_space(6.0);
        let ready = !busy && !app.batch_items.is_empty() && !app.batch_dest_dir.trim().is_empty();
        if ui
            .add_enabled(ready, accent_button("Iniciar Fila"))
            .clicked()
        {
            for item in &mut app.batch_items {
                item.status = BatchStatus::Pending;
            }
            let items: Vec<PathBuf> = app.batch_items.iter().map(|i| i.path.clone()).collect();
            let dest_dir = PathBuf::from(app.batch_dest_dir.trim());
            app.start_job(
                &ctx,
                JobRequest::Batch {
                    items,
                    dest_dir,
                    mode: app.batch_mode,
                    skip_system_update: app.batch_skip_system_update,
                    create_subfolder: app.batch_create_subfolder,
                },
            );
        }
    });
}
