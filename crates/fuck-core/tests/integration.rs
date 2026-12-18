use std::fs;
use std::path::{Path, PathBuf};

use fuck_core::{compress, extract, list, Format, Strategy};

fn tmp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("fuck_it_{}_{}", tag, std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

fn make_tree(dir: &Path) -> Vec<PathBuf> {
    let root = dir.join("input");
    fs::create_dir_all(root.join("sub")).unwrap();
    fs::write(root.join("a.txt"), "hello world! ".repeat(2000)).unwrap();
    fs::write(root.join("sub").join("b.txt"), "another file with repetition repetition repetition\n".repeat(500)).unwrap();
    let bin: Vec<u8> = (0..50000u32).map(|i| (i.wrapping_mul(2654435761) >> 24) as u8).collect();
    fs::write(root.join("c.bin"), &bin).unwrap();
    fs::write(root.join("empty.txt"), b"").unwrap();
    vec![root]
}

fn check_roundtrip(tag: &str, fmt: Format, password: Option<&str>, strategy: Strategy) {
    let d = tmp(tag);
    let inputs = make_tree(&d);
    let out = d.join(format!("out.{}", fmt.ext()));
    let sum = compress(&inputs, &out, Some(fmt), password, strategy, None).unwrap();
    assert!(sum.out_bytes > 0, "empty output");
    let (lfmt, items) = list(&out, password).unwrap();
    assert_eq!(lfmt, fmt);
    assert!(items.iter().any(|i| i.path.ends_with("a.txt")), "a.txt missing in {:?}", items);
    assert!(items.iter().any(|i| i.path.ends_with("empty.txt")), "empty.txt missing");
    let ex = d.join("ex");
    let es = extract(&out, &ex, password).unwrap();
    assert_eq!(es.format, fmt);
    assert_eq!(es.files, 4);
    let orig_a = fs::read(inputs[0].join("a.txt")).unwrap();
    let got_a = fs::read(ex.join("input").join("a.txt")).unwrap();
    assert_eq!(orig_a, got_a);
    let orig_b = fs::read(inputs[0].join("sub").join("b.txt")).unwrap();
    let got_b = fs::read(ex.join("input").join("sub").join("b.txt")).unwrap();
    assert_eq!(orig_b, got_b);
    let orig_c = fs::read(inputs[0].join("c.bin")).unwrap();
    let got_c = fs::read(ex.join("input").join("c.bin")).unwrap();
    assert_eq!(orig_c, got_c);
    assert_eq!(fs::read(ex.join("input").join("empty.txt")).unwrap().len(), 0);
    let _ = fs::remove_dir_all(&d);
}

#[test]
fn fuck_size_plain() {
    check_roundtrip("fuck_size_plain", Format::Fuck, None, Strategy::Size);
}
#[test]
fn fuck_fast_plain() {
    check_roundtrip("fuck_fast_plain", Format::Fuck, None, Strategy::Fast);
}
#[test]
fn fuck_store_plain() {
    check_roundtrip("fuck_store_plain", Format::Fuck, None, Strategy::Store);
}
#[test]
fn fuck_size_encrypted() {
    check_roundtrip("fuck_size_enc", Format::Fuck, Some("s3cret"), Strategy::Size);
}
#[test]
fn zip_roundtrip() {
    check_roundtrip("zip_rt", Format::Zip, None, Strategy::Size);
}
#[test]
fn tar_roundtrip() {
    check_roundtrip("tar_rt", Format::Tar, None, Strategy::Size);
}
#[test]
fn tgz_roundtrip() {
    check_roundtrip("tgz_rt", Format::TarGz, None, Strategy::Size);
}

#[test]
fn zip_encryption_rejected() {
    let d = tmp("zip_enc");
    let inputs = make_tree(&d);
    let out = d.join("x.zip");
    let r = compress(&inputs, &out, Some(Format::Zip), Some("pw"), Strategy::Size, None);
    assert!(r.is_err());
    let _ = fs::remove_dir_all(&d);
}

#[test]
fn single_file_compress() {
    let d = tmp("single");
    let f = d.join("one.txt");
    fs::write(&f, b"single file content ".repeat(100)).unwrap();
    let out = d.join("one.fuck");
    compress(&[f.clone()], &out, None, None, Strategy::Size, None).unwrap();
    let ex = d.join("ex");
    extract(&out, &ex, None).unwrap();
    assert_eq!(fs::read(ex.join("one.txt")).unwrap(), fs::read(&f).unwrap());
    let _ = fs::remove_dir_all(&d);
}
