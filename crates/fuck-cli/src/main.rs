use std::env;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use fuck_core::format::{codec_name, fuck_info};
use fuck_core::{compress, detect_format, extract, list, Format, Strategy};

const VERSION: &str = "0.1.0";

fn help() -> String {
    format!(
        r#"fuck {ver} - 自研压缩引擎 Fuck压缩 (.fuck 原生格式，兼容 zip / tar / tar.gz)

用法:
  fuck c <输入...> [-o 输出] [--format fuck|zip|tar|tgz] [-p 密码] [--strategy size|fast|store] [-l 1-9]
      压缩文件或目录。默认输出 .fuck 格式，策略 size（压到最小）。
  fuck x <压缩包> [-C 输出目录] [-p 密码]
      解压。自动按文件内容识别 fuck / zip / tar / tar.gz，不看后缀。
  fuck t <压缩包> [-p 密码]
      列出压缩包内容。
  fuck i <压缩包>
      查看 .fuck 头部信息（不涉及解密）。
  fuck --version | -h | --help

示例:
  fuck c mydir                 -> mydir.fuck
  fuck c a.txt b.txt --format zip -o out.zip
  fuck c mydir -p secret -o mydir.fuck
  fuck x mydir.fuck -C out
"#,
        ver = VERSION
    )
}

fn human(n: u64) -> String {
    if n < 1024 {
        format!("{} B", n)
    } else if n < 1024 * 1024 {
        format!("{:.2} KiB", n as f64 / 1024.0)
    } else if n < 1024 * 1024 * 1024 {
        format!("{:.2} MiB", n as f64 / (1024.0 * 1024.0))
    } else {
        format!("{:.2} GiB", n as f64 / (1024.0 * 1024.0 * 1024.0))
    }
}

struct Args {
    cmd: String,
    positional: Vec<String>,
    out: Option<String>,
    dir: Option<String>,
    format: Option<String>,
    password: Option<String>,
    strategy: Option<String>,
    level: Option<u32>,
}

fn parse_args(raw: &[String]) -> Result<Args, String> {
    let mut a = Args {
        cmd: String::new(),
        positional: Vec::new(),
        out: None,
        dir: None,
        format: None,
        password: None,
        strategy: None,
        level: None,
    };
    let mut i = 0usize;
    while i < raw.len() {
        let s = &raw[i];
        let mut next = |i: &mut usize, name: &str| -> Result<String, String> {
            *i += 1;
            raw.get(*i)
                .cloned()
                .ok_or_else(|| format!("选项 {} 缺少参数", name))
        };
        if s == "-h" || s == "--help" {
            a.cmd = "help".into();
        } else if s == "-V" || s == "--version" {
            a.cmd = "version".into();
        } else if s == "-o" || s == "--output" {
            a.out = Some(next(&mut i, s)?);
        } else if let Some(v) = s.strip_prefix("--output=") {
            a.out = Some(v.to_string());
        } else if s == "-C" || s == "--dir" {
            a.dir = Some(next(&mut i, s)?);
        } else if let Some(v) = s.strip_prefix("-C") {
            if !v.is_empty() {
                a.dir = Some(v.to_string());
            }
        } else if s == "-p" || s == "--password" {
            a.password = Some(next(&mut i, s)?);
        } else if let Some(v) = s.strip_prefix("--password=") {
            a.password = Some(v.to_string());
        } else if s == "--format" {
            a.format = Some(next(&mut i, s)?);
        } else if let Some(v) = s.strip_prefix("--format=") {
            a.format = Some(v.to_string());
        } else if s == "--strategy" {
            a.strategy = Some(next(&mut i, s)?);
        } else if let Some(v) = s.strip_prefix("--strategy=") {
            a.strategy = Some(v.to_string());
        } else if s == "-l" || s == "--level" {
            let v = next(&mut i, s)?;
            a.level = Some(v.parse::<u32>().map_err(|_| format!("无效级别: {}", v))?);
        } else if let Some(v) = s.strip_prefix("--level=") {
            a.level = Some(v.parse::<u32>().map_err(|_| format!("无效级别: {}", v))?);
        } else if s.starts_with('-') && s.len() > 1 {
            return Err(format!("未知选项: {}", s));
        } else if a.cmd.is_empty() {
            a.cmd = s.clone();
        } else {
            a.positional.push(s.clone());
        }
        i += 1;
    }
    Ok(a)
}

fn cmd_compress(a: &Args) -> Result<(), String> {
    if a.positional.is_empty() {
        return Err("没有输入文件。用法: fuck c <输入...> [-o 输出]".into());
    }
    let inputs: Vec<PathBuf> = a.positional.iter().map(PathBuf::from).collect();
    let fmt: Option<Format> = match &a.format {
        Some(f) => Some(Format::parse(f)?),
        None => None,
    };
    let strategy = match &a.strategy {
        Some(s) => Strategy::parse(s)?,
        None => Strategy::Size,
    };
    let out: PathBuf = if let Some(o) = &a.out {
        PathBuf::from(o)
    } else {
        let eff_fmt = fmt.or_else(|| Format::from_path(std::path::Path::new(a.out.as_deref().unwrap_or("")))).unwrap_or(Format::Fuck);
        let first = Path::new(&a.positional[0]);
        let base = first
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "archive".into());
        PathBuf::from(format!("{}.{}", base, eff_fmt.ext()))
    };
    let eff_fmt = fmt.or_else(|| Format::from_path(&out)).unwrap_or(Format::Fuck);
    let sum = compress(&inputs, &out, Some(eff_fmt), a.password.as_deref(), strategy, a.level)?;
    let ratio = if sum.raw_bytes > 0 {
        sum.out_bytes as f64 / sum.raw_bytes as f64 * 100.0
    } else {
        0.0
    };
    let save = if sum.raw_bytes > 0 {
        (1.0 - sum.out_bytes as f64 / sum.raw_bytes as f64) * 100.0
    } else {
        0.0
    };
    println!("压缩完成: {}", sum.out_path.display());
    println!(
        "  格式: {}{}  条目: {} (文件 {})",
        sum.format.label(),
        match sum.codec {
            Some(c) => format!(" [codec={}]", c),
            None => String::new(),
        },
        sum.entries,
        sum.files
    );
    if sum.encrypted {
        println!("  加密: 是 (XChaCha20-Poly1305 + Argon2id)");
    }
    println!(
        "  原始: {} ({} B) -> 压缩后: {} ({} B)",
        human(sum.raw_bytes),
        sum.raw_bytes,
        human(sum.out_bytes),
        sum.out_bytes
    );
    println!(
        "  压缩率: {:.2}%  节省: {:.2}%  用时: {} ms",
        ratio, save, sum.elapsed_ms
    );
    Ok(())
}

fn cmd_extract(a: &Args) -> Result<(), String> {
    let arc = a.positional.first().ok_or_else(|| "缺少压缩包路径".to_string())?;
    let outdir = PathBuf::from(a.dir.clone().unwrap_or_else(|| ".".to_string()));
    let sum = extract(std::path::Path::new(arc), &outdir, a.password.as_deref())?;
    println!(
        "解压完成: {} [{}] -> {}  ({} 个文件)",
        arc,
        sum.format.label(),
        sum.outdir.display(),
        sum.files
    );
    Ok(())
}

fn cmd_list(a: &Args) -> Result<(), String> {
    let arc = a.positional.first().ok_or_else(|| "缺少压缩包路径".to_string())?;
    let (fmt, items) = list(std::path::Path::new(arc), a.password.as_deref())?;
    println!("格式: {}  条目数: {}", fmt.label(), items.len());
    let total: u64 = items.iter().filter(|i| !i.is_dir).map(|i| i.size).sum();
    for it in &items {
        if it.is_dir {
            println!("         {}/", it.path.trim_end_matches('/'));
        } else {
            let extra = match &it.comp_size {
                Some(c) => format!("  comp={:<10} {}", c, it.method),
                None => String::new(),
            };
            println!("{:>12}  {}{}", it.size, it.path, extra);
        }
    }
    println!("总计: {} ({} B)", human(total), total);
    Ok(())
}

fn cmd_info(a: &Args) -> Result<(), String> {
    let arc = a.positional.first().ok_or_else(|| "缺少压缩包路径".to_string())?;
    let p = std::path::Path::new(arc);
    let head = {
        use std::io::Read;
        let mut f = std::fs::File::open(p).map_err(|e| format!("cannot open {}: {}", p.display(), e))?;
        let mut b = vec![0u8; 512];
        let n = f.read(&mut b).map_err(|e| e.to_string())?;
        b.truncate(n);
        b
    };
    let fmt = detect_format(&head)?;
    println!("文件: {}", p.display());
    println!("容器格式: {}", fmt.label());
    if fmt == Format::Fuck {
        let info = fuck_info(p)?;
        println!("版本: {}", info.version);
        println!("加密: {}", if info.encrypted { "是" } else { "否" });
        if info.encrypted {
            println!(
                "  cipher={} kdf={} (m={} KiB, t={}, p={})",
                info.cipher, info.kdf, info.kdf_m_kib, info.kdf_t, info.kdf_p
            );
        }
        println!(
            "  索引: codec={} 压缩后 {} B / 原始 {} B",
            codec_name(info.index_codec),
            info.index_comp_len,
            info.index_raw_len
        );
        println!(
            "  数据: codec={} 压缩后 {} B / 原始 {} B (落盘 {} B, 块大小 {} B)",
            codec_name(info.payload_codec),
            info.payload_comp_len,
            info.payload_raw_len,
            info.payload_stored_len,
            info.chunk_size
        );
    } else {
        println!("（兼容格式，用 fuck t 查看内容）");
    }
    println!("文件大小: {} ({} B)", human(std::fs::metadata(p).map(|m| m.len()).unwrap_or(0)), std::fs::metadata(p).map(|m| m.len()).unwrap_or(0));
    Ok(())
}

fn run() -> Result<(), String> {
    let raw: Vec<String> = env::args().skip(1).collect();
    if raw.is_empty() {
        print!("{}", help());
        return Ok(());
    }
    let a = parse_args(&raw)?;
    match a.cmd.as_str() {
        "c" | "compress" | "create" => cmd_compress(&a),
        "x" | "e" | "extract" | "decompress" => cmd_extract(&a),
        "t" | "list" => cmd_list(&a),
        "i" | "info" => cmd_info(&a),
        "help" => {
            print!("{}", help());
            Ok(())
        }
        "version" => {
            println!("fuck {}", VERSION);
            Ok(())
        }
        other => Err(format!("未知命令: {}。用 fuck --help 查看用法", other)),
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("错误: {}", e);
            ExitCode::from(1)
        }
    }
}
