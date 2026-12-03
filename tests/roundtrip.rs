use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::sync::atomic::AtomicBool;

use tempfile::tempdir;
use xiso_xbox::core::builder::{convert_iso_to_xiso, pack_folder_to_xiso};
use xiso_xbox::core::explorer::{extract_image, inspect_image, sanitize_relative_path};
use xiso_xbox::core::{DiscFormat, ExtractOptions, PackOptions, TreeNode};

fn collect_names(nodes: &[TreeNode], out: &mut Vec<String>) {
    for n in nodes {
        out.push(n.full_path.clone());
        collect_names(&n.children, out);
    }
}

fn create_sample_game_dir(root: &Path) {
    fs::create_dir_all(root.join("media/sub")).unwrap();
    fs::create_dir_all(root.join("$SystemUpdate")).unwrap();

    fs::write(root.join("default.xbe"), b"XBEH_FAKE_HEADER_1234567890").unwrap();
    fs::write(root.join("empty.dat"), b"").unwrap();

    // Multi-sector file (> 2048 bytes)
    let big_data: Vec<u8> = (0..12_345).map(|i| (i % 251) as u8).collect();
    fs::write(root.join("media/video.bik"), &big_data).unwrap();
    fs::write(root.join("media/sub/config.ini"), b"[xbox]\nlang=pt-BR\n").unwrap();

    fs::write(root.join("$SystemUpdate/su20076000"), b"UPDATE_PAYLOAD").unwrap();
}

#[test]
fn pack_inspect_extract_selective_and_convert_roundtrip() {
    let tmp = tempdir().unwrap();
    let src_dir = tmp.path().join("game_src");
    create_sample_game_dir(&src_dir);

    let xiso_path = tmp.path().join("game.xiso.iso");
    let cancel = AtomicBool::new(false);

    // 1. Pack folder skipping $SystemUpdate
    let pack_summary = pack_folder_to_xiso(
        &src_dir,
        &xiso_path,
        &PackOptions {
            skip_system_update: true,
        },
        &cancel,
        &mut |_| {},
    )
    .expect("pack_folder_to_xiso deve funcionar");

    assert_eq!(pack_summary.files_packed, 4);
    assert!(xiso_path.exists());

    // 2. Inspect generated XISO
    let (info, tree) = inspect_image(&xiso_path).expect("inspect_image deve funcionar");
    assert_eq!(info.format, DiscFormat::RawXiso);
    assert_eq!(info.file_count, 4);

    let mut all_paths = Vec::new();
    collect_names(&tree, &mut all_paths);
    assert!(!all_paths.iter().any(|p| p.contains("$SystemUpdate")));
    assert!(all_paths.iter().any(|p| p == "default.xbe"));
    assert!(all_paths.iter().any(|p| p == "empty.dat"));
    assert!(all_paths.iter().any(|p| p == "media/video.bik"));
    assert!(all_paths.iter().any(|p| p == "media/sub/config.ini"));

    // 3. Full extract and verify byte-for-byte (including 0-byte file)
    let extract_dir = tmp.path().join("extracted_full");
    let extract_summary = extract_image(
        &xiso_path,
        &extract_dir,
        None,
        &ExtractOptions {
            create_subfolder: true,
            skip_system_update: true,
            overwrite: true,
        },
        &cancel,
        &mut |_| {},
    )
    .expect("extract_image completo deve funcionar");

    assert_eq!(extract_summary.files_extracted, 4);
    let sub_root = extract_dir.join("game.xiso");
    assert_eq!(
        fs::read(sub_root.join("default.xbe")).unwrap(),
        b"XBEH_FAKE_HEADER_1234567890"
    );
    assert_eq!(fs::read(sub_root.join("empty.dat")).unwrap(), b"");
    let expected_big: Vec<u8> = (0..12_345).map(|i| (i % 251) as u8).collect();
    assert_eq!(
        fs::read(sub_root.join("media/video.bik")).unwrap(),
        expected_big
    );
    assert_eq!(
        fs::read(sub_root.join("media/sub/config.ini")).unwrap(),
        b"[xbox]\nlang=pt-BR\n"
    );

    // 4. Selective extract (single directory + single file)
    let selective_dir = tmp.path().join("extracted_sel");
    let mut selected = HashSet::new();
    selected.insert("media/sub".to_string());
    selected.insert("empty.dat".to_string());

    let sel_summary = extract_image(
        &xiso_path,
        &selective_dir,
        Some(&selected),
        &ExtractOptions {
            create_subfolder: false,
            skip_system_update: true,
            overwrite: true,
        },
        &cancel,
        &mut |_| {},
    )
    .expect("extração seletiva deve funcionar");

    assert_eq!(sel_summary.files_extracted, 2);
    assert!(selective_dir.join("empty.dat").exists());
    assert!(selective_dir.join("media/sub/config.ini").exists());
    assert!(!selective_dir.join("default.xbe").exists());
    assert!(!selective_dir.join("media/video.bik").exists());

    // 5. Convert XISO -> clean XISO
    let clean_xiso = tmp.path().join("game_clean.xiso.iso");
    let conv_summary = convert_iso_to_xiso(
        &xiso_path,
        &clean_xiso,
        &PackOptions {
            skip_system_update: true,
        },
        &cancel,
        &mut |_| {},
    )
    .expect("convert_iso_to_xiso deve funcionar");

    assert_eq!(conv_summary.files_packed, 4);

    let reextract_dir = tmp.path().join("reextracted");
    extract_image(
        &clean_xiso,
        &reextract_dir,
        None,
        &ExtractOptions {
            create_subfolder: false,
            skip_system_update: true,
            overwrite: true,
        },
        &cancel,
        &mut |_| {},
    )
    .expect("reextração da XISO convertida deve funcionar");

    assert_eq!(
        fs::read(reextract_dir.join("media/video.bik")).unwrap(),
        expected_big
    );
}

#[test]
fn cancellation_and_path_sanitization_behave_safely() {
    let tmp = tempdir().unwrap();
    let src_dir = tmp.path().join("game_src");
    create_sample_game_dir(&src_dir);

    let out_iso = tmp.path().join("cancelled.xiso.iso");
    let pre_cancelled = AtomicBool::new(true);

    let err = pack_folder_to_xiso(
        &src_dir,
        &out_iso,
        &PackOptions::default(),
        &pre_cancelled,
        &mut |_| {},
    )
    .unwrap_err();

    assert!(err.to_lowercase().contains("cancelada"));
    assert!(!out_iso.exists());

    assert!(sanitize_relative_path("../evil.txt").is_err());
    assert!(sanitize_relative_path("a/../../b.txt").is_err());
    assert_eq!(
        sanitize_relative_path("/media/sub/file:name?.bin").unwrap(),
        Path::new("media").join("sub").join("file_name_.bin")
    );
}
