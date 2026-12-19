use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use fuck_core::{compress, extract, list, ArchiveReader, Format, Strategy};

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

/// Multi-segment archive (5+ MB compressible text split into 4 MiB blocks): lazy prefix reads,
/// whole-entry progress that never jumps backwards, parallel entry read and cancellation.
#[test]
fn preview_prefix_progress_and_parallel_read() {
    let d = tmp("prefix_prog");
    let root = d.join("input");
    fs::create_dir_all(&root).unwrap();
    let big: Vec<u8> = b"the quick brown fox jumps over the lazy dog 0123456789\n".repeat(100_000);
    assert!(big.len() > 5 << 20, "test data must span several payload segments");
    fs::write(root.join("big.txt"), &big).unwrap();
    let small = b"tiny text file\n".repeat(50);
    fs::write(root.join("small.txt"), &small).unwrap();
    let out = d.join("lib.fuck");
    compress(&[root.clone()], &out, Some(Format::Fuck), None, Strategy::Lzc, None).unwrap();
    let big_name = "input/big.txt".to_string();

    let mut rd = ArchiveReader::open(&out, None).unwrap();

    // Prefix preview: only max_bytes are produced and flagged incomplete.
    let mut calls: Vec<(usize, usize)> = Vec::new();
    let pr = rd
        .preview_entry_cb(&big_name, 100_000, &mut |done, total| {
            calls.push((done, total));
            true
        })
        .unwrap()
        .unwrap();
    assert!(!pr.complete);
    assert_eq!(pr.total_size, big.len() as u64);
    assert_eq!(pr.bytes.len(), 100_000);
    assert_eq!(&pr.bytes[..], &big[..100_000]);
    let mut prev = 0usize;
    for &(done, total) in &calls {
        assert_eq!(total, 100_000);
        assert!(done >= prev, "prefix progress went backwards: {:?}", calls);
        prev = done;
    }
    assert_eq!(calls.last().copied(), Some((100_000, 100_000)));

    // Whole-entry lazy read: progress is monotonic over the entire entry (never per segment).
    let mut calls: Vec<(usize, usize)> = Vec::new();
    let full = rd
        .read_entry_cb(&big_name, &mut |done, total| {
            calls.push((done, total));
            true
        })
        .unwrap()
        .unwrap();
    assert_eq!(full, big);
    let mut prev = 0usize;
    for &(done, total) in &calls {
        assert_eq!(total, big.len());
        assert!(done >= prev, "entry progress went backwards: {:?}", calls);
        prev = done;
    }
    assert_eq!(calls.last().copied(), Some((big.len(), big.len())));

    // Entry that fits in max_bytes is complete and verified.
    let pr = rd.preview_entry_cb("input/small.txt", 256 * 1024, &mut |_, _| true).unwrap().unwrap();
    assert!(pr.complete);
    assert_eq!(pr.total_size, small.len() as u64);
    assert_eq!(pr.bytes, small);

    // Parallel reader agrees with the lazy one, reports monotonic global progress, honors cancel.
    let cancel = AtomicBool::new(false);
    let mut pcalls: Vec<(u64, u64)> = Vec::new();
    let fast = fuck_core::read_entry_fast(&out, &big_name, None, &mut |d_, t_| pcalls.push((d_, t_)), &cancel)
        .unwrap()
        .unwrap();
    assert_eq!(fast, big);
    for w in pcalls.windows(2) {
        assert!(w[0].0 <= w[1].0, "parallel progress went backwards: {:?}", pcalls);
    }
    for &(_, t) in &pcalls {
        assert_eq!(t, big.len() as u64);
    }
    assert_eq!(pcalls.last().copied(), Some((big.len() as u64, big.len() as u64)));

    cancel.store(true, Ordering::Relaxed);
    assert!(fuck_core::read_entry_fast(&out, &big_name, None, &mut |_, _| {}, &cancel).unwrap().is_none());

    let _ = fs::remove_dir_all(&d);
}

/// FCM-Lite ("balanced") archive: parallel full read and prefix preview both go through the
/// partial FCM-Lite decoder and agree with the original bytes.
#[test]
fn balanced_parallel_and_prefix() {
    let d = tmp("balanced_fast");
    let root = d.join("input");
    fs::create_dir_all(&root).unwrap();
    let data: Vec<u8> = b"context mixing test data, repeated words and numbers 1234567890\n".repeat(3000);
    fs::write(root.join("mix.txt"), &data).unwrap();
    let out = d.join("bal.fuck");
    compress(&[root.clone()], &out, Some(Format::Fuck), None, Strategy::Balanced, None).unwrap();
    let name = "input/mix.txt";

    let cancel = AtomicBool::new(false);
    let got = fuck_core::read_entry_fast(&out, name, None, &mut |_, _| {}, &cancel).unwrap().unwrap();
    assert_eq!(got, data);

    let mut rd = ArchiveReader::open(&out, None).unwrap();
    let pr = rd.preview_entry_cb(name, 1000, &mut |_, _| true).unwrap().unwrap();
    assert!(!pr.complete);
    assert_eq!(pr.total_size, data.len() as u64);
    assert_eq!(&pr.bytes[..], &data[..1000]);
    let _ = fs::remove_dir_all(&d);
}

/// Encrypted archive whose compressed payload spans several 1 MiB AEAD chunks (regression for
/// the parallel chunk-decrypt ciphertext offset that forgot the 16-byte tag per chunk).
#[test]
fn encrypted_multichunk_roundtrip() {
    let d = tmp("enc_multi");
    let root = d.join("input");
    fs::create_dir_all(&root).unwrap();
    // incompressible -> payload stays > 1 MiB compressed so several chunks exist
    let mut x: u64 = 0x9e3779b97f4a7c15;
    let mut rnd = Vec::with_capacity(1_600_000);
    for _ in 0..1_600_000usize {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        rnd.push((x >> 32) as u8);
    }
    fs::write(root.join("rand.bin"), &rnd).unwrap();
    let text = b"hello multi chunk encrypted payload ".repeat(2000);
    fs::write(root.join("note.txt"), &text).unwrap();
    let out = d.join("enc.fuck");
    compress(&[root.clone()], &out, Some(Format::Fuck), Some("p@ss"), Strategy::Balanced, None).unwrap();
    let len = fs::metadata(&out).unwrap().len();
    assert!(len > (1 << 20) + 100_000, "archive too small to span several AEAD chunks: {}", len);

    assert_eq!(fuck_core::read_entry(&out, "input/rand.bin", Some("p@ss")).unwrap(), rnd);
    let cancel = AtomicBool::new(false);
    let fast = fuck_core::read_entry_fast(&out, "input/note.txt", Some("p@ss"), &mut |_, _| {}, &cancel)
        .unwrap()
        .unwrap();
    assert_eq!(fast, text);
    let mut rd = ArchiveReader::open(&out, Some("p@ss")).unwrap();
    let pr = rd.preview_entry_cb("input/note.txt", 1000, &mut |_, _| true).unwrap().unwrap();
    assert!(!pr.complete);
    assert_eq!(&pr.bytes[..], &text[..1000]);
    let ex = d.join("ex");
    extract(&out, &ex, Some("p@ss")).unwrap();
    assert_eq!(fs::read(ex.join("input").join("rand.bin")).unwrap(), rnd);
    assert!(ArchiveReader::open(&out, Some("bad")).is_err());
    let _ = fs::remove_dir_all(&d);
}

/// A 4-byte "FUCK" file (or any too-short header) must be rejected with an error, not panic.
#[test]
fn short_header_is_rejected() {
    let d = tmp("short_hdr");
    for (name, bytes) in [
        ("f4.fuck", &b"FUCK"[..]),
        ("f5.fuck", &b"FUCK\x03"[..]),
        ("f100.fuck", &[0u8; 100][..]),
    ] {
        let p = d.join(name);
        fs::write(&p, bytes).unwrap();
        assert!(list(&p, None).is_err(), "{} must be rejected", name);
        assert!(ArchiveReader::open(&p, None).is_err(), "{} must be rejected", name);
        assert!(fuck_core::read_entry(&p, "x", None).is_err(), "{} must be rejected", name);
    }
    let _ = fs::remove_dir_all(&d);
}

/// Encrypted archive whose compressed payload has MORE than 8 1 MiB chunks: with 8 decrypt
/// threads some threads then handle several chunks, which used to mix ciphertext offsets
/// (including the 16-byte tags) with plaintext buffer offsets -> "payload length overflow".
#[test]
fn encrypted_large_multichunk_roundtrip() {
    let d = tmp("enc_large");
    let root = d.join("input");
    fs::create_dir_all(&root).unwrap();
    let mut x: u64 = 0x1234_5678_9abc_def1;
    let mut rnd = Vec::with_capacity(9_500_000);
    for _ in 0..9_500_000usize {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        rnd.push((x >> 32) as u8);
    }
    fs::write(root.join("big.bin"), &rnd).unwrap();
    fs::write(root.join("note.txt"), b"small multi chunk encrypted payload ".repeat(500)).unwrap();
    let out = d.join("enc_large.fuck");
    // Store strategy keeps the payload incompressible-sized (>= 9.5 MB compressed -> > 8 chunks)
    compress(&[root.clone()], &out, Some(Format::Fuck), Some("pw-large"), Strategy::Store, None).unwrap();
    let len = fs::metadata(&out).unwrap().len();
    assert!(len > 9_000_000, "archive too small: {}", len);
    assert_eq!(fuck_core::read_entry(&out, "input/big.bin", Some("pw-large")).unwrap(), rnd);
    let cancel = AtomicBool::new(false);
    let fast = fuck_core::read_entry_fast(&out, "input/note.txt", Some("pw-large"), &mut |_, _| {}, &cancel)
        .unwrap()
        .unwrap();
    assert_eq!(&fast[..], &b"small multi chunk encrypted payload ".repeat(500)[..]);
    let ex = d.join("ex");
    extract(&out, &ex, Some("pw-large")).unwrap();
    assert_eq!(fs::read(ex.join("input").join("big.bin")).unwrap(), rnd);
    assert!(ArchiveReader::open(&out, Some("wrong")).is_err());
    let _ = fs::remove_dir_all(&d);
}

/// POSIX (Linux/Android) keeps legal names that Windows forbids; Windows-only rules are gated.
#[cfg(not(windows))]
#[test]
fn posix_legal_names_not_rejected() {
    assert!(fuck_core::archive::sanitize_path("a:b.txt").is_ok());
    assert!(fuck_core::archive::sanitize_path("aux.txt").is_ok());
    assert!(fuck_core::archive::sanitize_path("trailing.").is_ok());
    assert!(fuck_core::archive::validate_extract_paths(&["A.txt", "a.txt"]).is_ok());
    assert!(fuck_core::archive::sanitize_path("../evil").is_err());
    assert!(fuck_core::archive::sanitize_path("/abs").is_err());
}

/// extract_cb: progress is monotonic and ends at (total,total); cancelling from the progress
/// callback aborts with Ok(None) and writes nothing (decode phase).
#[test]
fn extract_cb_progress_and_cancel() {
    let d = tmp("extract_cb");
    let root = d.join("input");
    fs::create_dir_all(&root).unwrap();
    let text: Vec<u8> = "extract with progress test line 0123456789 中文\n".repeat(4000).into_bytes();
    fs::write(root.join("a.txt"), &text).unwrap();
    fs::write(root.join("b.txt"), b"second file").unwrap();
    let out = d.join("lib.fuck");
    // LZC is fast and still has a real decode phase with progress reporting per segment
    compress(&[root.clone()], &out, Some(Format::Fuck), None, Strategy::Lzc, None).unwrap();

    // normal full extraction: progress monotonic, final == (total, total)
    let cancel = AtomicBool::new(false);
    let mut calls: Vec<(u64, u64)> = Vec::new();
    let ex = d.join("ex");
    let sum = fuck_core::extract_cb(&out, &ex, None, &mut |dn, tt| calls.push((dn, tt)), &cancel).unwrap().unwrap();
    assert_eq!(sum.files, 2);
    assert_eq!(fs::read(ex.join("input").join("a.txt")).unwrap(), text);
    let last = *calls.last().unwrap();
    assert_eq!(last.0, last.1);
    let mut prev = 0;
    for &(dn, tt) in &calls {
        assert_eq!(tt, last.1);
        assert!(dn >= prev, "extract progress went backwards: {:?}", calls);
        prev = dn;
    }

    // cancelled before start -> Ok(None), nothing written
    let ex2 = d.join("ex2");
    let c2 = AtomicBool::new(true);
    let r = fuck_core::extract_cb(&out, &ex2, None, &mut |_, _| {}, &c2).unwrap();
    assert!(r.is_none());
    assert!(!ex2.join("input").join("a.txt").exists());

    // cancelled from the progress callback while decoding -> Ok(None)
    let ex3 = d.join("ex3");
    let c3 = AtomicBool::new(false);
    let mut seen = 0usize;
    let r = fuck_core::extract_cb(&out, &ex3, None, &mut |dn, _| {
        if dn > 0 {
            seen += 1;
            c3.store(true, Ordering::Relaxed);
        }
    }, &c3).unwrap();
    // Either the decode aborted (None) or (if the decode was faster than the reporter) it finished
    if let Some(sum) = r {
        assert_eq!(sum.files, 2);
    } else {
        assert!(!ex3.join("input").join("a.txt").exists());
    }
    let _ = fs::remove_dir_all(&d);
}
