pub mod builder;
pub mod explorer;
pub mod worker;

use std::fs::File;
use std::io::{self, BufReader, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use xdvdfs::blockdev::OffsetWrapper;
use xdvdfs::layout::VolumeDescriptor;

pub const SECTOR_SIZE: usize = 2048;
pub const CHUNK_SIZE: usize = 1024 * 1024; // 1 MiB

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiscFormat {
    RawXiso,
    Xgd1Redump,
    Xgd2Redump,
    Xgd3Redump,
    Unknown(u64),
}

impl DiscFormat {
    pub fn from_offset(offset: u64) -> Self {
        match offset {
            0 => Self::RawXiso,
            405_798_912 => Self::Xgd1Redump,
            265_879_552 => Self::Xgd2Redump,
            34_078_720 => Self::Xgd3Redump,
            other => Self::Unknown(other),
        }
    }

    pub fn label(&self) -> String {
        match self {
            Self::RawXiso => "Raw XISO".to_string(),
            Self::Xgd1Redump => "Redump Xbox Clássico (XGD1)".to_string(),
            Self::Xgd2Redump => "Redump Xbox 360 (XGD2)".to_string(),
            Self::Xgd3Redump => "Redump Xbox 360 (XGD3)".to_string(),
            Self::Unknown(off) => format!("XDVDFS (offset {off} bytes)"),
        }
    }
}

#[derive(Clone, Debug)]
pub struct ImageInfo {
    pub path: PathBuf,
    pub format: DiscFormat,
    pub image_size_bytes: u64,
    pub content_size_bytes: u64,
    pub file_count: usize,
    pub dir_count: usize,
}

#[derive(Clone, Debug)]
pub struct TreeNode {
    pub name: String,
    pub full_path: String,
    pub is_dir: bool,
    pub size: u64,
    pub children: Vec<TreeNode>,
}

#[derive(Clone, Debug)]
pub struct ExtractOptions {
    pub create_subfolder: bool,
    pub skip_system_update: bool,
    pub overwrite: bool,
}

impl Default for ExtractOptions {
    fn default() -> Self {
        Self {
            create_subfolder: true,
            skip_system_update: true,
            overwrite: true,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct PackOptions {
    pub skip_system_update: bool,
}

#[derive(Clone, Debug, Default)]
pub struct ProgressUpdate {
    pub current_file: String,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub files_done: usize,
    pub files_total: usize,
    pub phase: String,
}

#[derive(Clone, Debug)]
pub struct ExtractSummary {
    pub dest_root: PathBuf,
    pub files_extracted: usize,
    pub dirs_created: usize,
    pub bytes_written: u64,
}

#[derive(Clone, Debug)]
pub struct BuildSummary {
    pub output_iso: PathBuf,
    pub output_size_bytes: u64,
    pub files_packed: usize,
    pub bytes_packed: u64,
}

pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;

    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.2} MB", b / MB)
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

pub fn is_system_update_path(rel_path: &str) -> bool {
    let trimmed = rel_path.trim_start_matches(['/', '\\']);
    let first_segment = trimmed.split(['/', '\\']).next().unwrap_or("");
    first_segment.eq_ignore_ascii_case("$SystemUpdate")
}

pub fn normalize_rel_path(parent: &str, name: &str) -> String {
    let parent = parent.trim_matches('/');
    let name = name.trim_matches('/');
    if parent.is_empty() {
        name.to_string()
    } else {
        format!("{parent}/{name}")
    }
}

pub type OpenedXdvdfs = (OffsetWrapper<BufReader<File>, io::Error>, VolumeDescriptor, DiscFormat);

pub fn open_xdvdfs_image(path: &Path) -> Result<OpenedXdvdfs, String> {
    let file = File::open(path)
        .map_err(|e| format!("Não foi possível abrir '{}': {e}", path.display()))?;
    let reader = BufReader::with_capacity(CHUNK_SIZE, file);
    let mut wrapper = OffsetWrapper::new(reader).map_err(|e| {
        format!(
            "Arquivo '{}' não é uma imagem Xbox XISO/XDVDFS válida ({e}).",
            path.display()
        )
    })?;

    let offset = wrapper
        .seek(SeekFrom::Start(0))
        .map_err(|e| format!("Erro ao detectar offset da imagem: {e}"))?;
    let format = DiscFormat::from_offset(offset);

    let volume = xdvdfs::read::read_volume(&mut wrapper).map_err(|e| {
        format!(
            "Falha ao ler cabeçalho XDVDFS de '{}': {e}",
            path.display()
        )
    })?;

    Ok((wrapper, volume, format))
}
