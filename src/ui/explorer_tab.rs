use std::collections::HashSet;
use std::path::PathBuf;

use eframe::egui;

use crate::core::worker::JobRequest;
use crate::core::{format_bytes, ExtractOptions, TreeNode};

use super::app::XisoApp;
use super::{accent_button, card_frame, TEXT_MUTED, XBOX_GREEN_BRIGHT};

pub fn show(app: &mut XisoApp, ui: &mut egui::Ui) {
    let busy = app.is_busy();
    let ctx = ui.ctx().clone();

    card_frame().show(ui, |ui| {
        ui.label(
            egui::RichText::new("Imagem de origem (.iso / .xiso)")
                .strong()
                .size(13.5),
        );
        ui.horizontal(|ui| {
            let edit = egui::TextEdit::singleline(&mut app.explorer_iso_path)
                .hint_text("Selecione ou arraste um arquivo .iso / .xiso aqui...")
                .desired_width(ui.available_width() - 220.0);
            ui.add_enabled(!busy, edit);

            if ui.add_enabled(!busy, egui::Button::new("Selecionar ISO...")).clicked() {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("Imagens Xbox ISO", &["iso", "xiso"])
                    .add_filter("Todos os arquivos", &["*"])
                    .pick_file()
                {
                    app.load_iso_for_explorer(&ctx, path);
                }
            }

            if ui
                .add_enabled(
                    !busy && !app.explorer_iso_path.trim().is_empty(),
                    egui::Button::new("Analisar"),
                )
                .clicked()
            {
                let p = PathBuf::from(app.explorer_iso_path.trim());
                app.load_iso_for_explorer(&ctx, p);
            }
        });

        if let Some(info) = &app.loaded_info {
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    egui::RichText::new(format!("Formato: {}", info.format.label()))
                        .strong()
                        .color(XBOX_GREEN_BRIGHT),
                );
                ui.separator();
                ui.label(format!("Tamanho do arquivo: {}", format_bytes(info.image_size_bytes)));
                ui.separator();
                ui.label(format!("Conteúdo: {}", format_bytes(info.content_size_bytes)));
                ui.separator();
                ui.label(format!("{} arquivos • {} pastas", info.file_count, info.dir_count));
            });
        } else {
            ui.label(
                egui::RichText::new(
                    "Suporta imagens Raw XISO e dumps Redump (Xbox Clássico XGD1 e Xbox 360 XGD2/XGD3).",
                )
                .size(11.5)
                .color(TEXT_MUTED),
            );
        }
    });

    ui.add_space(10.0);

    // Tree explorer card
    card_frame().show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Conteúdo da imagem").strong().size(13.5));
            ui.add_space(12.0);
            ui.add(
                egui::TextEdit::singleline(&mut app.explorer_search)
                    .hint_text("Filtrar arquivos...")
                    .desired_width(220.0),
            );

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let has_tree = !app.loaded_tree.is_empty();
                if ui
                    .add_enabled(!busy && has_tree, egui::Button::new("Limpar seleção"))
                    .clicked()
                {
                    app.selected_paths.clear();
                }
                if ui
                    .add_enabled(!busy && has_tree, egui::Button::new("Selecionar tudo"))
                    .clicked()
                {
                    let tree = app.loaded_tree.clone();
                    for node in &tree {
                        collect_all_paths(node, &mut app.selected_paths);
                    }
                }
            });
        });

        let selected_bytes = compute_selected_bytes(&app.loaded_tree, &app.selected_paths);
        ui.label(
            egui::RichText::new(format!(
                "Selecionados: {} item(ns) ({})",
                app.selected_paths.len(),
                format_bytes(selected_bytes)
            ))
            .size(11.5)
            .color(TEXT_MUTED),
        );

        ui.separator();

        let filter = app.explorer_search.trim().to_ascii_lowercase();
        let avail_h = (ui.available_height() - 135.0).max(150.0);

        egui::ScrollArea::vertical()
            .id_salt("explorer_tree_scroll")
            .max_height(avail_h)
            .min_scrolled_height(avail_h)
            .show(ui, |ui| {
                if app.loaded_tree.is_empty() {
                    ui.vertical_centered(|ui| {
                        ui.add_space(40.0);
                        ui.label(
                            egui::RichText::new("Nenhuma imagem carregada.")
                                .color(TEXT_MUTED)
                                .size(13.0),
                        );
                    });
                } else {
                    let tree = app.loaded_tree.clone();
                    for node in &tree {
                        draw_tree_node(ui, node, &filter, &mut app.selected_paths, busy);
                    }
                }
            });
    });

    ui.add_space(10.0);

    // Destination and extraction actions
    card_frame().show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Pasta de destino:").strong());
            let edit = egui::TextEdit::singleline(&mut app.explorer_dest_dir)
                .hint_text("Escolha onde extrair os arquivos...")
                .desired_width(ui.available_width() - 170.0);
            ui.add_enabled(!busy, edit);

            if ui.add_enabled(!busy, egui::Button::new("Escolher pasta...")).clicked() {
                if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                    app.explorer_dest_dir = dir.display().to_string();
                }
            }
        });

        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.add_enabled(
                !busy,
                egui::Checkbox::new(
                    &mut app.explorer_create_subfolder,
                    "Criar subpasta com o nome da ISO",
                ),
            );
            ui.add_enabled(
                !busy,
                egui::Checkbox::new(
                    &mut app.explorer_skip_system_update,
                    "Ignorar pasta $SystemUpdate",
                ),
            );
            ui.add_enabled(
                !busy,
                egui::Checkbox::new(&mut app.explorer_overwrite, "Sobrescrever existentes"),
            );
        });

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let can_extract = !busy
                && app.loaded_info.is_some()
                && !app.explorer_dest_dir.trim().is_empty();
            let can_extract_selected = can_extract && !app.selected_paths.is_empty();

            if ui
                .add_enabled(can_extract, accent_button("Extrair Tudo"))
                .clicked()
            {
                let iso_path = PathBuf::from(app.explorer_iso_path.trim());
                let dest_dir = PathBuf::from(app.explorer_dest_dir.trim());
                app.start_job(
                    &ctx,
                    JobRequest::Extract {
                        iso_path,
                        dest_dir,
                        selected_paths: None,
                        options: ExtractOptions {
                            create_subfolder: app.explorer_create_subfolder,
                            skip_system_update: app.explorer_skip_system_update,
                            overwrite: app.explorer_overwrite,
                        },
                    },
                );
            }

            if ui
                .add_enabled(can_extract_selected, egui::Button::new("Extrair Selecionados"))
                .clicked()
            {
                let iso_path = PathBuf::from(app.explorer_iso_path.trim());
                let dest_dir = PathBuf::from(app.explorer_dest_dir.trim());
                let selected = app.selected_paths.clone();
                app.start_job(
                    &ctx,
                    JobRequest::Extract {
                        iso_path,
                        dest_dir,
                        selected_paths: Some(selected),
                        options: ExtractOptions {
                            create_subfolder: false,
                            skip_system_update: app.explorer_skip_system_update,
                            overwrite: app.explorer_overwrite,
                        },
                    },
                );
            }
        });
    });
}

fn node_matches_filter(node: &TreeNode, filter: &str) -> bool {
    if filter.is_empty() {
        return true;
    }
    if node.name.to_ascii_lowercase().contains(filter)
        || node.full_path.to_ascii_lowercase().contains(filter)
    {
        return true;
    }
    node.children.iter().any(|c| node_matches_filter(c, filter))
}

fn collect_all_paths(node: &TreeNode, selected: &mut HashSet<String>) {
    selected.insert(node.full_path.clone());
    for child in &node.children {
        collect_all_paths(child, selected);
    }
}

fn remove_all_paths(node: &TreeNode, selected: &mut HashSet<String>) {
    selected.remove(&node.full_path);
    for child in &node.children {
        remove_all_paths(child, selected);
    }
}

fn compute_selected_bytes(nodes: &[TreeNode], selected: &HashSet<String>) -> u64 {
    let mut sum = 0u64;
    for node in nodes {
        if node.is_dir {
            if selected.contains(&node.full_path) {
                sum += node.size;
            } else {
                sum += compute_selected_bytes(&node.children, selected);
            }
        } else if selected.contains(&node.full_path) {
            sum += node.size;
        }
    }
    sum
}

fn draw_tree_node(
    ui: &mut egui::Ui,
    node: &TreeNode,
    filter: &str,
    selected: &mut HashSet<String>,
    busy: bool,
) {
    if !node_matches_filter(node, filter) {
        return;
    }

    let mut is_checked = selected.contains(&node.full_path);

    if node.is_dir {
        ui.horizontal(|ui| {
            let cb = ui.add_enabled(!busy, egui::Checkbox::without_text(&mut is_checked));
            if cb.changed() {
                if is_checked {
                    collect_all_paths(node, selected);
                } else {
                    remove_all_paths(node, selected);
                }
            }

            let id = ui.make_persistent_id(&node.full_path);
            let header = egui::CollapsingHeader::new(
                egui::RichText::new(format!("[DIR] {}  ({})", node.name, format_bytes(node.size)))
                    .strong(),
            )
            .id_salt(id)
            .default_open(!filter.is_empty());

            header.show(ui, |ui| {
                for child in &node.children {
                    draw_tree_node(ui, child, filter, selected, busy);
                }
            });
        });
    } else {
        ui.horizontal(|ui| {
            let cb = ui.add_enabled(!busy, egui::Checkbox::without_text(&mut is_checked));
            if cb.changed() {
                if is_checked {
                    selected.insert(node.full_path.clone());
                } else {
                    selected.remove(&node.full_path);
                }
            }
            ui.label(format!("  • {}", node.name));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    egui::RichText::new(format_bytes(node.size))
                        .size(11.5)
                        .color(TEXT_MUTED),
                );
            });
        });
    }
}
