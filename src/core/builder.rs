use std::fs::{self, File};
use std::io::{self, BufWriter, ErrorKind, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use xdvdfs::blockdev::BlockDeviceWrite;
use xdvdfs::write::fs::{FileEntry, Filesystem, PathVec, StdFilesystem, XDVDFSFilesystem};
use xdvdfs::write::img::{create_xdvdfs_image, ProgressInfo};

use super::{
    is_system_update_path, open_xdvdfs_image, BuildSummary, PackOptions, ProgressUpdate,
};

struct ProgressReporter<'a> {
    on_progress: &'a mut (dyn FnMut(ProgressUpdate) + Send),
    bytes_done: Arc<AtomicU64>,
    bytes_total: u64,
    files_done: usize,
    files_total: usize,
    current_file: String,
    phase: String,
    last_emit: Instant,
}

impl<'a> ProgressReporter<'a> {
    fn new(
        on_progress: &'a mut (dyn FnMut(ProgressUpdate) + Send),
        bytes_done: Arc<AtomicU64>,
        bytes_total: u64,
        files_total: usize,
        phase: &str,
    ) -> Self {
        Self {
            on_progress,
            bytes_done,
            bytes_total,
            files_done: 0,
            files_total,
            current_file: String::new(),
            phase: phase.to_string(),
            last_emit: Instant::now() - Duration::from_secs(1),
        }
    }

    fn emit(&mut self, force: bool) {
        if force || self.last_emit.elapsed() >= Duration::from_millis(50) {
            (self.on_progress)(ProgressUpdate {
                current_file: self.current_file.clone(),
                bytes_done: self.bytes_done.load(Ordering::Relaxed),
                bytes_total: self.bytes_total,
                files_done: self.files_done,
                files_total: self.files_total,
                phase: self.phase.clone(),
            });
            self.last_emit = Instant::now();
        }
    }
}

struct ProgressCancelWriter<'a, W> {
    inner: W,
    cancel: &'a AtomicBool,
    bytes_done: Arc<AtomicU64>,
    counting_file_data: Arc<AtomicBool>,
    reporter: &'a Mutex<ProgressReporter<'a>>,
}

impl<'a, W: Write + Seek> Write for ProgressCancelWriter<'a, W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err(io::Error::new(
                ErrorKind::Interrupted,
                "Operação cancelada pelo usuário.",
            ));
        }

        let written = self.inner.write(buf)?;
        if self.counting_file_data.load(Ordering::Relaxed) {
            self.bytes_done.fetch_add(written as u64, Ordering::Relaxed);
            if let Ok(mut rep) = self.reporter.lock() {
                rep.emit(false);
            }
        }
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

impl<'a, W: Seek> Seek for ProgressCancelWriter<'a, W> {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.inner.seek(pos)
    }
}

impl<'a, W: Write + Seek + BlockDeviceWrite<io::Error> + Send + Sync> BlockDeviceWrite<io::Error>
    for ProgressCancelWriter<'a, W>
{
    fn write(&mut self, offset: u64, buffer: &[u8]) -> io::Result<()> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err(io::Error::new(
                ErrorKind::Interrupted,
                "Operação cancelada pelo usuário.",
            ));
        }

        self.inner.seek(SeekFrom::Start(offset))?;
        self.inner.write_all(buffer)?;

        if self.counting_file_data.load(Ordering::Relaxed) {
            self.bytes_done
                .fetch_add(buffer.len() as u64, Ordering::Relaxed);
            if let Ok(mut rep) = self.reporter.lock() {
                rep.emit(false);
            }
        }
        Ok(())
    }

    fn len(&mut self) -> io::Result<u64> {
        BlockDeviceWrite::len(&mut self.inner)
    }
}

struct CancelableFilteredFs<'a, F> {
    inner: F,
    skip_system_update: bool,
    cancel: &'a AtomicBool,
    counting_file_data: Arc<AtomicBool>,
    reporter: &'a Mutex<ProgressReporter<'a>>,
}

impl<'a, F, W> Filesystem<W, io::Error, io::Error> for CancelableFilteredFs<'a, F>
where
    F: Filesystem<W, io::Error, io::Error>,
    W: BlockDeviceWrite<io::Error>,
{
    fn read_dir(&mut self, path: &PathVec) -> Result<Vec<FileEntry>, io::Error> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err(io::Error::new(
                ErrorKind::Interrupted,
                "Operação cancelada pelo usuário.",
            ));
        }

        let mut entries = self.inner.read_dir(path)?;
        if self.skip_system_update && path.is_root() {
            entries.retain(|e| !e.name.eq_ignore_ascii_case("$SystemUpdate"));
        }
        Ok(entries)
    }

    fn copy_file_in(
        &mut self,
        src: &PathVec,
        dest: &mut W,
        offset: u64,
        size: u64,
    ) -> Result<u64, io::Error> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err(io::Error::new(
                ErrorKind::Interrupted,
                "Operação cancelada pelo usuário.",
            ));
        }

        let rel = src.as_string().trim_start_matches('/').to_string();
        if let Ok(mut rep) = self.reporter.lock() {
            rep.current_file = rel;
            rep.emit(false);
        }

        self.counting_file_data.store(true, Ordering::Relaxed);
        let res = self.inner.copy_file_in(src, dest, offset, size);
        self.counting_file_data.store(false, Ordering::Relaxed);

        if res.is_ok() {
            if let Ok(mut rep) = self.reporter.lock() {
                rep.files_done += 1;
                rep.emit(false);
            }
        }
        res
    }

    fn copy_file_buf(
        &mut self,
        src: &PathVec,
        buf: &mut [u8],
        offset: u64,
    ) -> Result<u64, io::Error> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err(io::Error::new(
                ErrorKind::Interrupted,
                "Operação cancelada pelo usuário.",
            ));
        }
        self.inner.copy_file_buf(src, buf, offset)
    }

    fn path_to_string(&self, path: &PathVec) -> String {
        self.inner.path_to_string(path)
    }
}

fn scan_host_dir(dir: &Path, skip_system_update: bool) -> Result<(usize, u64), String> {
    fn walk(
        dir: &Path,
        is_root: bool,
        skip_system_update: bool,
        files: &mut usize,
        bytes: &mut u64,
    ) -> Result<(), String> {
        let entries = fs::read_dir(dir)
            .map_err(|e| format!("Erro ao ler pasta '{}': {e}", dir.display()))?;
        for entry in entries {
            let entry = entry.map_err(|e| format!("Erro ao ler entrada em '{}': {e}", dir.display()))?;
            let path = entry.path();
            if is_root
                && skip_system_update
                && entry
                    .file_name()
                    .to_string_lossy()
                    .eq_ignore_ascii_case("$SystemUpdate")
            {
                continue;
            }
            let meta = entry
                .metadata()
                .map_err(|e| format!("Erro ao ler metadados de '{}': {e}", path.display()))?;
            if meta.is_dir() {
                walk(&path, false, skip_system_update, files, bytes)?;
            } else if meta.is_file() {
                *files += 1;
                *bytes += meta.len();
            }
        }
        Ok(())
    }

    let mut files = 0usize;
    let mut bytes = 0u64;
    walk(dir, true, skip_system_update, &mut files, &mut bytes)?;
    Ok((files, bytes))
}

fn is_output_inside_source(source_dir: &Path, output_iso: &Path) -> bool {
    let Ok(src_canon) = fs::canonicalize(source_dir) else {
        return false;
    };
    let Some(out_parent) = output_iso.parent() else {
        return false;
    };
    let Ok(out_parent_canon) = fs::canonicalize(out_parent) else {
        return false;
    };
    out_parent_canon.starts_with(&src_canon)
}

fn is_same_file(a: &Path, b: &Path) -> bool {
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(ca), Ok(cb)) => ca == cb,
        _ => a == b,
    }
}

struct PackJobMeta<'a> {
    output_iso: &'a Path,
    options: &'a PackOptions,
    files_total: usize,
    bytes_total: u64,
    phase: &'a str,
    done_phase: &'a str,
}

fn execute_pack<F>(
    inner_fs: F,
    meta: PackJobMeta<'_>,
    cancel: &AtomicBool,
    on_progress: &mut (dyn FnMut(ProgressUpdate) + Send),
) -> Result<BuildSummary, String>
where
    F: for<'a> Filesystem<ProgressCancelWriter<'a, BufWriter<File>>, io::Error, io::Error>,
{
    let PackJobMeta {
        output_iso,
        options,
        files_total,
        bytes_total,
        phase,
        done_phase,
    } = meta;
    let bytes_done = Arc::new(AtomicU64::new(0));
    let counting_file_data = Arc::new(AtomicBool::new(false));
    let reporter = Mutex::new(ProgressReporter::new(
        on_progress,
        Arc::clone(&bytes_done),
        bytes_total,
        files_total,
        phase,
    ));
    if let Ok(mut rep) = reporter.lock() {
        rep.current_file = "Preparando imagem...".to_string();
        rep.emit(true);
    }

    let out_file = File::options()
        .write(true)
        .truncate(true)
        .create(true)
        .open(output_iso)
        .map_err(|e| format!("Não foi possível criar '{}': {e}", output_iso.display()))?;
    let buf_writer = BufWriter::with_capacity(4 * 1024 * 1024, out_file);

    let result = {
        let mut writer = ProgressCancelWriter {
            inner: buf_writer,
            cancel,
            bytes_done: Arc::clone(&bytes_done),
            counting_file_data: Arc::clone(&counting_file_data),
            reporter: &reporter,
        };
        let mut fs = CancelableFilteredFs {
            inner: inner_fs,
            skip_system_update: options.skip_system_update,
            cancel,
            counting_file_data,
            reporter: &reporter,
        };

        let pack_res = create_xdvdfs_image(&mut fs, &mut writer, |info| {
            if let Ok(mut rep) = reporter.lock() {
                match info {
                    ProgressInfo::DirAdded(name, _) => {
                        rep.current_file = format!("Diretório: {name}");
                        rep.emit(false);
                    }
                    ProgressInfo::FileAdded(name, _) => {
                        rep.current_file = name;
                        rep.emit(false);
                    }
                    ProgressInfo::FinishedPacking => {
                        rep.current_file = "Finalizando cabeçalho...".to_string();
                        rep.emit(true);
                    }
                    _ => {}
                }
            }
        });

        match pack_res {
            Ok(()) => writer.flush().map_err(|e| {
                format!(
                    "Erro ao finalizar gravação de '{}': {e}",
                    output_iso.display()
                )
            }),
            Err(e) => {
                if cancel.load(Ordering::Relaxed) {
                    Err("Operação cancelada pelo usuário.".to_string())
                } else {
                    Err(format!("Erro ao gerar XISO: {e}"))
                }
            }
        }
    };

    if let Err(err) = result {
        let _ = fs::remove_file(output_iso);
        return Err(err);
    }

    let output_size_bytes = fs::metadata(output_iso).map(|m| m.len()).unwrap_or(0);

    if let Ok(mut rep) = reporter.lock() {
        rep.current_file = "Concluído".to_string();
        rep.phase = done_phase.to_string();
        rep.emit(true);
    }

    Ok(BuildSummary {
        output_iso: output_iso.to_path_buf(),
        output_size_bytes,
        files_packed: files_total,
        bytes_packed: bytes_done.load(Ordering::Relaxed),
    })
}

pub fn pack_folder_to_xiso(
    source_dir: &Path,
    output_iso: &Path,
    options: &PackOptions,
    cancel: &AtomicBool,
    on_progress: &mut (dyn FnMut(ProgressUpdate) + Send),
) -> Result<BuildSummary, String> {
    if cancel.load(Ordering::Relaxed) {
        return Err("Operação cancelada pelo usuário.".to_string());
    }
    if !source_dir.is_dir() {
        return Err(format!(
            "A pasta de origem '{}' não existe ou não é um diretório.",
            source_dir.display()
        ));
    }
    if let Some(parent) = output_iso.parent() {
        fs::create_dir_all(parent).map_err(|e| {
            format!(
                "Não foi possível criar o diretório '{}': {e}",
                parent.display()
            )
        })?;
    }
    if is_output_inside_source(source_dir, output_iso) {
        return Err(
            "O arquivo XISO de saída não pode estar dentro da própria pasta de origem.".to_string(),
        );
    }

    let (files_total, bytes_total) = scan_host_dir(source_dir, options.skip_system_update)?;
    if files_total == 0 {
        return Err("A pasta de origem não contém arquivos para empacotar.".to_string());
    }

    execute_pack(
        StdFilesystem::create(source_dir),
        PackJobMeta {
            output_iso,
            options,
            files_total,
            bytes_total,
            phase: "Empacotando pasta em XISO",
            done_phase: "XISO gerada com sucesso",
        },
        cancel,
        on_progress,
    )
}

pub fn convert_iso_to_xiso(
    source_iso: &Path,
    output_iso: &Path,
    options: &PackOptions,
    cancel: &AtomicBool,
    on_progress: &mut (dyn FnMut(ProgressUpdate) + Send),
) -> Result<BuildSummary, String> {
    if cancel.load(Ordering::Relaxed) {
        return Err("Operação cancelada pelo usuário.".to_string());
    }
    if is_same_file(source_iso, output_iso) {
        return Err(
            "O arquivo de destino não pode ser o mesmo que o arquivo de origem.".to_string(),
        );
    }
    if let Some(parent) = output_iso.parent() {
        fs::create_dir_all(parent).map_err(|e| {
            format!(
                "Não foi possível criar o diretório '{}': {e}",
                parent.display()
            )
        })?;
    }

    let (mut dev, volume, _format) = open_xdvdfs_image(source_iso)?;
    let tree = volume
        .root_table
        .file_tree(&mut dev)
        .map_err(|e| format!("Erro ao analisar árvore de arquivos da ISO: {e}"))?;

    let mut files_total = 0usize;
    let mut bytes_total = 0u64;
    for (parent, node) in &tree {
        if node.node.dirent.is_directory() {
            continue;
        }
        let name = node
            .name_str::<io::Error>()
            .map_err(|e| format!("Erro ao decodificar nome de arquivo: {e}"))?;
        let rel = if parent.trim_matches('/').is_empty() {
            name.into_owned()
        } else {
            format!("{}/{}", parent.trim_matches('/'), name)
        };
        if options.skip_system_update && is_system_update_path(&rel) {
            continue;
        }
        files_total += 1;
        bytes_total += node.node.dirent.data.size as u64;
    }

    let xdvdfs_fs = XDVDFSFilesystem::new(dev)
        .ok_or_else(|| "Falha ao inicializar leitor XDVDFS da imagem de origem.".to_string())?;

    execute_pack(
        xdvdfs_fs,
        PackJobMeta {
            output_iso,
            options,
            files_total,
            bytes_total,
            phase: "Convertendo ISO para XISO limpa",
            done_phase: "Conversão finalizada",
        },
        cancel,
        on_progress,
    )
}
