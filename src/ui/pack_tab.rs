use std::path::PathBuf;

use eframe::egui;

use crate::core::explorer::sanitize_folder_name;
use crate::core::worker::JobRequest;
use crate::core::PackOptions;

use super::app::{PackMode, XisoApp};
use super::{accent_button, card_frame, TEXT_MUTED};

pub fn set_source_dir(app: &mut XisoApp, dir: PathBuf) {
    if app.pack_output_iso.trim().is_empty() {
        let name = dir
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("jogo");
        if let Some(parent) = dir.parent() {
            let out = parent.join(format!("{}.xiso.iso", sanitize_folder_name(name)));
            app.pack_output_iso = out.display().to_string();
        }
    }
    app.pack_source_dir = dir.display().to_string();
}

pub fn set_source_iso(app: &mut XisoApp, iso: PathBuf) {
    if app.pack_output_iso.trim().is_empty() {
        let stem = iso
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("jogo");
        if let Some(parent) = iso.parent() {
            let out = parent.join(format!("{}.xiso.iso", sanitize_folder_name(stem)));
            app.pack_output_iso = out.display().to_string();
        }
    }
    app.pack_source_iso = iso.display().to_string();
}

pub fn show(app: &mut XisoApp, ui: &mut egui::Ui) {
    let busy = app.is_busy();
    let ctx = ui.ctx().clone();

    card_frame().show(ui, |ui| {
        ui.label(egui::RichText::new("Modo de criação").strong().size(13.5));
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.add_enabled(
                !busy,
                egui::RadioButton::new(
                    app.pack_mode == PackMode::FolderToXiso,
                    "Pasta de jogo -> XISO",
                ),
            )
            .clicked()
            .then(|| app.pack_mode = PackMode::FolderToXiso);

            ui.add_space(16.0);

            ui.add_enabled(
                !busy,
                egui::RadioButton::new(
                    app.pack_mode == PackMode::IsoToCleanXiso,
                    "ISO Redump / XDVDFS -> XISO limpa (direto)",
                ),
            )
            .clicked()
            .then(|| app.pack_mode = PackMode::IsoToCleanXiso);
        });

        ui.add_space(4.0);
        let desc = match app.pack_mode {
            PackMode::FolderToXiso => {
                "Empacota uma pasta contendo default.xbe / arquivos do jogo em uma imagem XISO compatível com emuladores e Xbox."
            }
            PackMode::IsoToCleanXiso => {
                "Lê diretamente uma ISO Redump (XGD1/XGD2/XGD3) ou XISO existente e gera uma XISO limpa sem partição de vídeo ou preenchimento."
            }
        };
        ui.label(egui::RichText::new(desc).size(11.5).color(TEXT_MUTED));
    });

    ui.add_space(10.0);

    card_frame().show(ui, |ui| {
        match app.pack_mode {
            PackMode::FolderToXiso => {
                ui.label(egui::RichText::new("Pasta de origem do jogo").strong());
                ui.horizontal(|ui| {
                    let edit = egui::TextEdit::singleline(&mut app.pack_source_dir)
                        .hint_text("Selecione ou arraste a pasta com os arquivos do jogo...")
                        .desired_width(ui.available_width() - 170.0);
                    ui.add_enabled(!busy, edit);

                    if ui
                        .add_enabled(!busy, egui::Button::new("Escolher pasta..."))
                        .clicked()
                    {
                        if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                            set_source_dir(app, dir);
                        }
                    }
                });
            }
            PackMode::IsoToCleanXiso => {
                ui.label(egui::RichText::new("Imagem ISO de origem").strong());
                ui.horizontal(|ui| {
                    let edit = egui::TextEdit::singleline(&mut app.pack_source_iso)
                        .hint_text("Selecione ou arraste a ISO Redump/XISO de origem...")
                        .desired_width(ui.available_width() - 170.0);
                    ui.add_enabled(!busy, edit);

                    if ui
                        .add_enabled(!busy, egui::Button::new("Escolher ISO..."))
                        .clicked()
                    {
                        if let Some(iso) = rfd::FileDialog::new()
                            .add_filter("Imagens Xbox ISO", &["iso", "xiso"])
                            .add_filter("Todos os arquivos", &["*"])
                            .pick_file()
                        {
                            set_source_iso(app, iso);
                        }
                    }
                });
            }
        }

        ui.add_space(8.0);
        ui.label(egui::RichText::new("Arquivo XISO de saída").strong());
        ui.horizontal(|ui| {
            let edit = egui::TextEdit::singleline(&mut app.pack_output_iso)
                .hint_text("Caminho do arquivo .iso de destino...")
                .desired_width(ui.available_width() - 170.0);
            ui.add_enabled(!busy, edit);

            if ui
                .add_enabled(!busy, egui::Button::new("Salvar como..."))
                .clicked()
            {
                if let Some(out) = rfd::FileDialog::new()
                    .add_filter("Imagem XISO", &["iso", "xiso"])
                    .set_file_name("jogo.xiso.iso")
                    .save_file()
                {
                    app.pack_output_iso = out.display().to_string();
                }
            }
        });

        ui.add_space(6.0);
        ui.add_enabled(
            !busy,
            egui::Checkbox::new(
                &mut app.pack_skip_system_update,
                "Ignorar pasta $SystemUpdate",
            ),
        );

        ui.add_space(10.0);
        let ready = match app.pack_mode {
            PackMode::FolderToXiso => {
                !app.pack_source_dir.trim().is_empty() && !app.pack_output_iso.trim().is_empty()
            }
            PackMode::IsoToCleanXiso => {
                !app.pack_source_iso.trim().is_empty() && !app.pack_output_iso.trim().is_empty()
            }
        };

        if ui
            .add_enabled(!busy && ready, accent_button("Gerar XISO"))
            .clicked()
        {
            let output_iso = PathBuf::from(app.pack_output_iso.trim());
            let options = PackOptions {
                skip_system_update: app.pack_skip_system_update,
            };
            match app.pack_mode {
                PackMode::FolderToXiso => {
                    let source_dir = PathBuf::from(app.pack_source_dir.trim());
                    app.start_job(
                        &ctx,
                        JobRequest::PackFolder {
                            source_dir,
                            output_iso,
                            options,
                        },
                    );
                }
                PackMode::IsoToCleanXiso => {
                    let source_iso = PathBuf::from(app.pack_source_iso.trim());
                    app.start_job(
                        &ctx,
                        JobRequest::ConvertIso {
                            source_iso,
                            output_iso,
                            options,
                        },
                    );
                }
            }
        }
    });
}
