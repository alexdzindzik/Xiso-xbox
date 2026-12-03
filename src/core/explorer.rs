use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use xdvdfs::blockdev::BlockDeviceRead;
use xdvdfs::layout::DirectoryEntryNode;

use super::{
    is_system_update_path, normalize_rel_path, open_xdvdfs_image, ExtractOptions, ExtractSummary,
    ImageInfo, ProgressUpdate, TreeNode, CHUNK_SIZE,
};

struct FlatEntry {
    full_path: String,
    size: u64,
    node: DirectoryEntryNode,
}

fn sanitize_component(component: &str) -> String {
    component
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            _ => c,
        })
        .collect()
}

pub fn sanitize_relative_path(rel_path: &str) -> Result<PathBuf, String> {
    if rel_path.contains('\0') {
        return Err("Caminho inválido na imagem: contém byte nulo.".to_string());
    }

    let mut out = PathBuf::new();
    for raw in rel_path.split(['/', '\\']) {
        if raw.is_empty() || raw == "." {
            continue;
        }
        if raw == ".." {
            return Err(format!(
                "Caminho inseguro detectado na imagem (traversal): '{rel_path}'"
            ));
        }
        let clean = sanitize_component(raw);
        if clean.is_empty() || clean == "." || clean == ".." {
            return Err(format!("Nome de arquivo inválido na imagem: '{rel_path}'"));
        }
        out.push(clean);
    }

    if out.as_os_str().is_empty() {
        return Err(format!("Caminho vazio na imagem: '{rel_path}'"));
    }

    Ok(out)
}

pub fn sanitize_folder_name(name: &str) -> String {
    let cleaned = sanitize_component(name).trim().trim_end_matches('.').to_string();
    if cleaned.is_empty() || cleaned == "." || cleaned == ".." {
        "xiso_extraida".to_string()
    } else {
        cleaned
    }
}

fn build_tree_from_flat(
    raw_entries: &[(String, DirectoryEntryNode)],
) -> Result<(Vec<TreeNode>, usize, usize, u64), String> {
    let mut children_by_parent: BTreeMap<String, Vec<(String, String, bool, u64)>> =
        BTreeMap::new();
    let mut file_count = 0usize;
    let mut dir_count = 0usize;
    let mut content_size = 0u64;

    for (parent, node) in raw_entries {
        let name = node
            .name_str::<std::io::Error>()
            .map_err(|e| format!("Erro ao decodificar nome de arquivo: {e}"))?
            .into_owned();
        let parent_norm = parent.trim_matches('/').to_string();
        let full_path = normalize_rel_path(&parent_norm, &name);
        let is_dir = node.node.dirent.is_directory();
        let size = if is_dir {
            0
        } else {
            node.node.dirent.data.size as u64
        };

        if is_dir {
            dir_count += 1;
        } else {
            file_count += 1;
            content_size += size;
        }

        children_by_parent
            .entry(parent_norm)
            .or_default()
            .push((name, full_path, is_dir, size));
    }

    fn assemble(
        parent: &str,
        map: &mut BTreeMap<String, Vec<(String, String, bool, u64)>>,
    ) -> Vec<TreeNode> {
        let mut items = map.remove(parent).unwrap_or_default();
        items.sort_by(|a, b| {
            b.2.cmp(&a.2)
                .then_with(|| a.0.to_ascii_lowercase().cmp(&b.0.to_ascii_lowercase()))
        });

        items
            .into_iter()
            .map(|(name, full_path, is_dir, size)| {
                let children = if is_dir {
                    assemble(&full_path, map)
                } else {
                    Vec::new()
                };
                let computed_size = if is_dir {
                    children.iter().map(|c| c.size).sum()
                } else {
                    size
                };
                TreeNode {
                    name,
                    full_path,
                    is_dir,
                    size: computed_size,
                    children,
                }
            })
            .collect()
    }

    let roots = assemble("", &mut children_by_parent);
    Ok((roots, file_count, dir_count, content_size))
}

pub fn inspect_image(path: &Path) -> Result<(ImageInfo, Vec<TreeNode>), String> {
    let image_size_bytes = fs::metadata(path)
        .map_err(|e| format!("Erro ao ler metadados de '{}': {e}", path.display()))?
        .len();

    let (mut dev, volume, format) = open_xdvdfs_image(path)?;
    let raw_entries = volume
        .root_table
        .file_tree(&mut dev)
        .map_err(|e| format!("Erro ao listar arquivos da imagem: {e}"))?;

    let (tree, file_count, dir_count, content_size_bytes) = build_tree_from_flat(&raw_entries)?;

    let info = ImageInfo {
        path: path.to_path_buf(),
        format,
        image_size_bytes,
        content_size_bytes,
        file_count,
        dir_count,
    };

    Ok((info, tree))
}

fn is_path_selected(full_path: &str, selected_paths: &HashSet<String>) -> bool {
    if selected_paths.contains(full_path) {
        return true;
    }

    let mut prefix = String::new();
    for part in full_path.split('/') {
        if !prefix.is_empty() {
            prefix.push('/');
        }
        prefix.push_str(part);
        if selected_paths.contains(&prefix) {
            return true;
        }
    }

    false
}

pub fn extract_image(
    iso_path: &Path,
    dest_dir: &Path,
    selected_paths: Option<&HashSet<String>>,
    options: &ExtractOptions,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(ProgressUpdate),
) -> Result<ExtractSummary, String> {
    if cancel.load(Ordering::Relaxed) {
        return Err("Operação cancelada pelo usuário.".to_string());
    }

    let (mut dev, volume, _format) = open_xdvdfs_image(iso_path)?;
    let raw_entries = volume
        .root_table
        .file_tree(&mut dev)
        .map_err(|e| format!("Erro ao ler estrutura da imagem: {e}"))?;

    let dest_root = if options.create_subfolder && selected_paths.is_none() {
        let stem = iso_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("xiso_extraida");
        dest_dir.join(sanitize_folder_name(stem))
    } else {
        dest_dir.to_path_buf()
    };

    let mut dirs_to_create = Vec::new();
    let mut files_to_extract = Vec::new();

    for (parent, node) in raw_entries {
        let name = node
            .name_str::<std::io::Error>()
            .map_err(|e| format!("Erro ao decodificar nome de entrada: {e}"))?
            .into_owned();
        let parent_norm = parent.trim_matches('/');
        let full_path = normalize_rel_path(parent_norm, &name);

        if options.skip_system_update && is_system_update_path(&full_path) {
            continue;
        }

        if let Some(selected) = selected_paths {
            if !is_path_selected(&full_path, selected) {
                continue;
            }
        }

        let is_dir = node.node.dirent.is_directory();
        let size = if is_dir {
            0
        } else {
            node.node.dirent.data.size as u64
        };

        let entry = FlatEntry {
            full_path,
            size,
            node,
        };

        if is_dir {
            dirs_to_create.push(entry);
        } else {
            files_to_extract.push(entry);
        }
    }

    let files_total = files_to_extract.len();
    let bytes_total: u64 = files_to_extract.iter().map(|f| f.size).sum();

    fs::create_dir_all(&dest_root).map_err(|e| {
        format!(
            "Não foi possível criar a pasta de destino '{}': {e}",
            dest_root.display()
        )
    })?;

    on_progress(ProgressUpdate {
        current_file: "Preparando diretórios...".to_string(),
        bytes_done: 0,
        bytes_total,
        files_done: 0,
        files_total,
        phase: "Extraindo arquivos".to_string(),
    });

    let mut dirs_created = 0usize;
    for dir_entry in &dirs_to_create {
        if cancel.load(Ordering::Relaxed) {
            return Err("Operação cancelada pelo usuário.".to_string());
        }
        let rel = sanitize_relative_path(&dir_entry.full_path)?;
        let target_dir = dest_root.join(rel);
        fs::create_dir_all(&target_dir).map_err(|e| {
            format!(
                "Erro ao criar diretório '{}': {e}",
                target_dir.display()
            )
        })?;
        dirs_created += 1;
    }

    let mut buf = vec![0u8; CHUNK_SIZE];
    let mut bytes_done = 0u64;
    let mut files_done = 0usize;
    let mut last_emit = Instant::now();

    for entry in files_to_extract {
        if cancel.load(Ordering::Relaxed) {
            return Err("Operação cancelada pelo usuário.".to_string());
        }

        let rel = sanitize_relative_path(&entry.full_path)?;
        let target_file = dest_root.join(&rel);
        if let Some(parent_dir) = target_file.parent() {
            fs::create_dir_all(parent_dir).map_err(|e| {
                format!(
                    "Erro ao criar diretório pai '{}': {e}",
                    parent_dir.display()
                )
            })?;
        }

        if !options.overwrite && target_file.exists() {
            bytes_done += entry.size;
            files_done += 1;
            on_progress(ProgressUpdate {
                current_file: entry.full_path,
                bytes_done,
                bytes_total,
                files_done,
                files_total,
                phase: "Extraindo arquivos".to_string(),
            });
            continue;
        }

        if entry.size == 0 {
            File::create(&target_file).map_err(|e| {
                format!("Erro ao criar arquivo vazio '{}': {e}", target_file.display())
            })?;
            files_done += 1;
            if last_emit.elapsed() >= Duration::from_millis(50) || files_done == files_total {
                on_progress(ProgressUpdate {
                    current_file: entry.full_path,
                    bytes_done,
                    bytes_total,
                    files_done,
                    files_total,
                    phase: "Extraindo arquivos".to_string(),
                });
                last_emit = Instant::now();
            }
            continue;
        }

        let mut out_file = File::create(&target_file).map_err(|e| {
            format!("Erro ao criar arquivo '{}': {e}", target_file.display())
        })?;

        let total_size = entry.size as u32;
        let mut copied = 0u32;

        while copied < total_size {
            if cancel.load(Ordering::Relaxed) {
                drop(out_file);
                let _ = fs::remove_file(&target_file);
                return Err("Operação cancelada pelo usuário.".to_string());
            }

            let to_copy = std::cmp::min(CHUNK_SIZE as u32, total_size - copied);
            let slice = &mut buf[..to_copy as usize];
            let read_offset = entry
                .node
                .node
                .dirent
                .data
                .offset::<std::io::Error>(copied)
                .map_err(|e| format!("Erro de offset ao ler '{}': {e}", entry.full_path))?;

            if let Err(e) = dev.read(read_offset, slice) {
                drop(out_file);
                let _ = fs::remove_file(&target_file);
                return Err(format!("Erro de leitura em '{}': {e}", entry.full_path));
            }

            if let Err(e) = out_file.write_all(slice) {
                drop(out_file);
                let _ = fs::remove_file(&target_file);
                return Err(format!(
                    "Erro ao gravar '{}': {e}",
                    target_file.display()
                ));
            }

            copied += to_copy;
            bytes_done += to_copy as u64;

            if last_emit.elapsed() >= Duration::from_millis(50) {
                on_progress(ProgressUpdate {
                    current_file: entry.full_path.clone(),
                    bytes_done,
                    bytes_total,
                    files_done,
                    files_total,
                    phase: "Extraindo arquivos".to_string(),
                });
                last_emit = Instant::now();
            }
        }

        files_done += 1;
        if last_emit.elapsed() >= Duration::from_millis(50) || files_done == files_total {
            on_progress(ProgressUpdate {
                current_file: entry.full_path,
                bytes_done,
                bytes_total,
                files_done,
                files_total,
                phase: "Extraindo arquivos".to_string(),
            });
            last_emit = Instant::now();
        }
    }

    on_progress(ProgressUpdate {
        current_file: "Concluído".to_string(),
        bytes_done,
        bytes_total,
        files_done,
        files_total,
        phase: "Extração finalizada".to_string(),
    });

    Ok(ExtractSummary {
        dest_root,
        files_extracted: files_done,
        dirs_created,
        bytes_written: bytes_done,
    })
}
