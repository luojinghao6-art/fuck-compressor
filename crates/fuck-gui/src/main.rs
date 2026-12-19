#![cfg_attr(all(not(debug_assertions), target_os = "windows"), windows_subsystem = "windows")]

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontFamily, FontId, Pos2, Rect, Sense, Stroke, StrokeKind,
    Vec2,
};
use fuck_core::{Format, Strategy};

// ---------------- palette (template B: 经典工具栏) ----------------
const C_BLUE: Color32 = Color32::from_rgb(0x1f, 0x5f, 0xbf);
const C_BLUE_DARK: Color32 = Color32::from_rgb(0x1a, 0x4f, 0xa0);
const C_PANEL: Color32 = Color32::from_rgb(0xff, 0xff, 0xff);
const C_SOFT: Color32 = Color32::from_rgb(0xf6, 0xf8, 0xfa);
const C_FG: Color32 = Color32::from_rgb(0x18, 0x22, 0x2c);
const C_MUTED: Color32 = Color32::from_rgb(0x5b, 0x6b, 0x78);
const C_DIM: Color32 = Color32::from_rgb(0x7c, 0x8b, 0x98);
const C_LINE: Color32 = Color32::from_rgb(0xdd, 0xe3, 0xe9);
const C_ROWLINE: Color32 = Color32::from_rgb(0xee, 0xf1, 0xf4);
const C_SEL: Color32 = Color32::from_rgb(0xe8, 0xf1, 0xfd);
const C_HOVER: Color32 = Color32::from_rgb(0xf3, 0xf8, 0xfe);
const C_GOOD: Color32 = Color32::from_rgb(0x17, 0x72, 0x4a);
const C_PILL_BG: Color32 = Color32::from_rgb(0xea, 0xf1, 0xfb);
const C_PILL_LINE: Color32 = Color32::from_rgb(0xc9, 0xdc, 0xf6);
const C_PILL_FG: Color32 = Color32::from_rgb(0x1d, 0x4f, 0x9e);

const ICON_FOLDER: Color32 = Color32::from_rgb(0xe2, 0xa2, 0x3b);
const ICON_TEXT: Color32 = Color32::from_rgb(0x7f, 0x93, 0xa6);
const ICON_EXE: Color32 = Color32::from_rgb(0x1f, 0x5f, 0xbf);
const ICON_ZIP: Color32 = Color32::from_rgb(0x6b, 0x57, 0xc9);

fn font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

// ---------------- data model ----------------

#[derive(Clone)]
struct Row {
    name: String,
    size: u64,
    mtime: u64,
    comp: Option<u64>,
    is_dir: bool,
}

#[derive(Clone)]
struct ArchiveView {
    path: PathBuf,
    format: Format,
    size: u64,
    total_raw: u64,
    files: usize,
    dirs: usize,
    rows: Vec<Row>,
    encrypted: bool,
    version: Option<u8>,
    codec: String,
}

impl ArchiveView {
    fn file_name(&self) -> String {
        self.path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| self.path.to_string_lossy().to_string())
    }
    fn saved_pct(&self) -> f64 {
        if self.total_raw == 0 {
            0.0
        } else {
            (1.0 - self.size as f64 / self.total_raw as f64) * 100.0
        }
    }
}

enum TaskOut {
    /// (preview_gen, row, real_size, complete, bytes) — `complete == false` means `bytes` is only
    /// a decoded prefix of the entry (large text/binary files are previewed from a prefix).
    Preview(Result<(u64, usize, u64, bool, Vec<u8>), (u64, usize, String)>),
    Reader(u64, Result<Arc<Mutex<fuck_core::ArchiveReader>>, String>),
    Listed(Result<ArchiveView, String>),
    Compressed(Result<(ArchiveView, String, Option<String>), String>),
    Extracted(Result<(String, PathBuf), String>),
    Opened(Result<(String, String), String>),
    Progress(u64, u64),
    /// Preview decode progress: (preview_gen, row, produced_in_segment, target_in_segment)
    PreviewProg(u64, usize, u64, u64),
    /// Preview skipped instantly with a neutral note (e.g. expensive FCM decode for a binary file).
    PreviewNote(u64, usize, String),
    Tested(Result<String, String>),
}

struct CompressDialog {
    inputs: Vec<PathBuf>,
    fmt_idx: usize,
    strat_idx: usize,
    out_path: String,
    use_pw: bool,
    pw: String,
    pw2: String,
    err: Option<String>,
    total_bytes: u64,
    total_items: usize,
    confirm_overwrite: bool,
}

struct PasswordDialog {
    prompt: String,
    input: String,
    err: Option<String>,
    action: Pending,
}

enum Pending {
    List(PathBuf),
    Extract { archive: PathBuf, dest: PathBuf },
    Test(PathBuf),
}

enum PreviewState {
    Empty,
    Loading,
    Text {
        text: String,
        enc: &'static str,
        truncated: bool,
    },
    Hex {
        text: String,
        shown: usize,
        total: usize,
    },
    Image {
        tex: Option<egui::TextureHandle>,
        w: usize,
        h: usize,
    },
    Dir {
        children: usize,
    },
    TooBig(u64),
    Note(String),
    Error(String),
}

enum Modal {
    None,
    PickInput,
    Compress(CompressDialog),
    Password(PasswordDialog),
    Message { title: String, text: String },
    Info(String),
}

#[derive(Clone, Copy, PartialEq)]
enum MenuAct {
    OpenArchive,
    AddCompress,
    AddFiles,
    AddFolder,
    Extract,
    ExtractHere,
    Test,
    Refresh,
    Report,
    TogglePreview,
    OpenFolder,
    OpenDefault,
    OpenAs,
    GoUp,
    Clear,
    About,
    Quit,
}

struct FuckApp {
    archive: Option<ArchiveView>,
    archive_pw: Option<String>,
    selected: Option<usize>,
    status: String,
    active: usize,
    tx: Sender<TaskOut>,
    rx: Receiver<TaskOut>,
    started: Instant,
    modal: Modal,
    preview_gen: u64,
    preview_state: PreviewState,
    preview_cancel: Option<Arc<AtomicBool>>,
    preview_prog: (u64, u64),
    pv_show: bool,
    pending_open: Option<PathBuf>,
    last_title: String,
    last_done_dir: Option<PathBuf>,
    last_opened: Option<String>,
    cwd: Vec<String>,
    archive_gen: u64,
    reader: Option<Arc<Mutex<fuck_core::ArchiveReader>>>,
    reader_loading: bool,
    reader_failed: bool,
    progress: (u64, u64),
    // automation/test driver (enabled when env FUCK_GUI_CTL is set)
    auto_dir: Option<PathBuf>,
    auto_off: u64,
    shot_req: Option<String>,
    pending_shot: Option<PathBuf>,
}

impl FuckApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        install_fonts(&cc.egui_ctx);
        cc.egui_ctx.set_visuals(egui::Visuals::light());
        let (tx, rx) = mpsc::channel();
        let mut app = FuckApp {
            archive: None,
            archive_pw: None,
            selected: None,
            status: "就绪 · 拖入文件或文件夹开始压缩，或用「文件 → 打开压缩包」".to_string(),
            active: 0,
            tx,
            rx,
            started: Instant::now(),
            modal: Modal::None,
            preview_gen: 0,
            preview_state: PreviewState::Empty,
            preview_cancel: None,
            preview_prog: (0, 0),
            pv_show: false,
            pending_open: None,
            last_title: String::new(),
            last_done_dir: None,
            last_opened: None,
            cwd: Vec::new(),
            archive_gen: 0,
            reader: None,
            reader_loading: false,
            reader_failed: false,
            progress: (0, 0),
            auto_dir: std::env::var_os("FUCK_GUI_CTL").map(PathBuf::from).filter(|p| !p.as_os_str().is_empty()),
            auto_off: 0,
            shot_req: None,
            pending_shot: None,
        };
        if let Some(d) = &app.auto_dir {
            let _ = std::fs::create_dir_all(d);
            auto_log(d, "READY");
        }
        if let Some(arg) = std::env::args_os().nth(1) {
            let p = PathBuf::from(arg);
            if p.is_file() && (looks_like_archive(&p) || has_archive_ext(&p)) {
                app.begin_open(&cc.egui_ctx, p, None);
            } else if p.exists() {
                // right-click "compress with Fuck压缩": file or folder -> open compress dialog directly
                app.open_compress_dialog(vec![p]);
            } else {
                app.status = format!("路径不存在：{}", p.display());
            }
        }
        app
    }

    fn begin_open(&mut self, ctx: &egui::Context, path: PathBuf, pw: Option<String>) {
        self.pending_open = Some(path.clone());
        if pw.is_none() {
            self.archive_pw = None;
        }
        if let Ok(info) = fuck_core::format::fuck_info(&path) {
            if info.encrypted && pw.is_none() {
                self.status = format!("请输入密码以打开 {} …", file_name_of(&path));
                self.modal = Modal::Password(PasswordDialog {
                    prompt: format!("「{}」已加密，请输入密码：", file_name_of(&path)),
                    input: String::new(),
                    err: None,
                    action: Pending::List(path),
                });
                return;
            }
        }
        self.active += 1;
        self.progress = (0, 0);
        self.started = Instant::now();
        self.status = format!("正在打开 {} …", file_name_of(&path));
        let tx = self.tx.clone();
        let ctx2 = ctx.clone();
        std::thread::spawn(move || {
            let res = build_view(&path, pw.as_deref());
            let _ = tx.send(TaskOut::Listed(res));
            ctx2.request_repaint();
        });
    }

    fn begin_extract_flow(&mut self, ctx: &egui::Context, archive: PathBuf) {
        let is_enc = fuck_core::format::fuck_info(&archive)
            .map(|i| i.encrypted)
            .unwrap_or(false);
        let Some(dest) = rfd::FileDialog::new()
            .set_title("解压到文件夹")
            .pick_folder()
        else {
            return;
        };
        if is_enc {
            self.modal = Modal::Password(PasswordDialog {
                prompt: format!("「{}」已加密，请输入密码：", file_name_of(&archive)),
                input: String::new(),
                err: None,
                action: Pending::Extract { archive, dest },
            });
            return;
        }
        self.spawn_extract(ctx, archive, dest, None);
    }

    fn spawn_extract(&mut self, ctx: &egui::Context, archive: PathBuf, dest: PathBuf, pw: Option<String>) {
        self.active += 1;
        self.progress = (0, 0);
        self.started = Instant::now();
        self.status = format!("正在解压 {} …", file_name_of(&archive));
        let tx = self.tx.clone();
        let ctx2 = ctx.clone();
        let dest_out = dest.clone();
        std::thread::spawn(move || {
            let res = match fuck_core::extract(&archive, &dest, pw.as_deref()) {
                Ok(s) => Ok((
                    format!("解压完成 · {} 个文件 → {}", s.files, dest.display()),
                    dest_out,
                )),
                Err(e) => Err(e),
            };
            let _ = tx.send(TaskOut::Extracted(res));
            ctx2.request_repaint();
        });
    }

    /// Extract the currently open archive next to itself into `<parent>/<stem>/`.
    fn extract_here(&mut self, ctx: &egui::Context, dest: PathBuf) {
        let Some(a) = self.archive.clone() else { return };
        if self.busy() {
            self.status = "有任务正在进行中，请稍候…".to_string();
            return;
        }
        if a.encrypted && self.archive_pw.is_none() {
            self.modal = Modal::Password(PasswordDialog {
                prompt: format!("「{}」已加密，请输入密码：", a.file_name()),
                input: String::new(),
                err: None,
                action: Pending::Extract { archive: a.path.clone(), dest },
            });
        } else {
            self.spawn_extract(ctx, a.path.clone(), dest, self.archive_pw.clone());
        }
    }

    fn default_extract_dir(&self, archive: &Path) -> PathBuf {
        let base = archive.parent().unwrap_or(Path::new(".")).to_path_buf();
        let stem = archive
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "out".into());
        base.join(stem)
    }

    fn busy(&self) -> bool {
        self.active > 0
    }

    fn begin_test(&mut self, ctx: &egui::Context, archive: PathBuf, pw: Option<String>) {
        if fuck_core::format::fuck_info(&archive)
            .map(|i| i.encrypted)
            .unwrap_or(false)
            && pw.is_none()
        {
            self.modal = Modal::Password(PasswordDialog {
                prompt: format!("「{}」已加密，请输入密码后测试：", file_name_of(&archive)),
                input: String::new(),
                err: None,
                action: Pending::Test(archive),
            });
            return;
        }
        self.spawn_test(ctx, archive, pw);
    }

    fn spawn_test(&mut self, ctx: &egui::Context, archive: PathBuf, pw: Option<String>) {
        self.active += 1;
        self.progress = (0, 0);
        self.started = Instant::now();
        self.status = format!("正在测试 {} …", file_name_of(&archive));
        let tx = self.tx.clone();
        let ctx2 = ctx.clone();
        std::thread::spawn(move || {
            let res = (|| -> Result<String, String> {
                let stamp = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos())
                    .unwrap_or(0);
                let tmp = std::env::temp_dir().join(format!("fuck_gui_test_{}_{}", std::process::id(), stamp));
                let r = fuck_core::extract(&archive, &tmp, pw.as_deref());
                let _ = std::fs::remove_dir_all(&tmp);
                match r {
                    Ok(s) => Ok(format!("测试通过 · {} 个文件校验一致（CRC32 + SHA-256）", s.files)),
                    Err(e) => Err(format!("测试失败：{}", e)),
                }
            })();
            let _ = tx.send(TaskOut::Tested(res));
            ctx2.request_repaint();
        });
    }

    fn open_compress_dialog(&mut self, inputs: Vec<PathBuf>) {
        if inputs.is_empty() {
            return;
        }
        let first = &inputs[0];
        let (parent, base) = match (first.parent(), first.file_name()) {
            (Some(p), Some(n)) if !p.as_os_str().is_empty() => (p.to_path_buf(), n.to_string_lossy().to_string()),
            (_, Some(n)) => (
                std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
                n.to_string_lossy().to_string(),
            ),
            _ => (PathBuf::from("."), "archive".to_string()),
        };
        let out = parent.join(format!("{}.fuck", base));
        let (total_bytes, total_items) = path_stats(&inputs);
        self.modal = Modal::Compress(CompressDialog {
            inputs,
            fmt_idx: 0,
            strat_idx: 0,
            out_path: out.to_string_lossy().to_string(),
            use_pw: false,
            pw: String::new(),
            pw2: String::new(),
            err: None,
            total_bytes,
            total_items,
            confirm_overwrite: false,
        });
    }

    fn start_compress(&mut self, ctx: &egui::Context, d: CompressDialog) {
        self.active += 1;
        self.progress = (0, 0);
        self.started = Instant::now();
        let fmt = match d.fmt_idx {
            0 => Format::Fuck,
            1 => Format::Zip,
            _ => Format::TarGz,
        };
        let strat = match d.strat_idx {
            0 => Strategy::Balanced,
            1 => Strategy::Size,
            2 => Strategy::Fast,
            _ => Strategy::Store,
        };
        let out = PathBuf::from(d.out_path.trim());
        if out.as_os_str().is_empty() {
            return;
        }
        let pw = if d.use_pw && fmt == Format::Fuck {
            Some(d.pw.clone())
        } else {
            None
        };
        self.status = format!("正在压缩 {} 项 → {} …", d.inputs.len(), file_name_of(&out));
        let tx = self.tx.clone();
        let ctx2 = ctx.clone();
        let inputs = d.inputs.clone();
        std::thread::spawn(move || {
            let mut last_sent: u64 = 0;
            let tx_cb = tx.clone();
            let ctx_cb = ctx2.clone();
            let mut cb = move |done: u64, total: u64| {
                if done >= last_sent.saturating_add(64 << 10) || (total > 0 && done >= total) {
                    last_sent = done;
                    let _ = tx_cb.send(TaskOut::Progress(done, total));
                    ctx_cb.request_repaint();
                }
            };
            let res = (|| -> Result<(ArchiveView, String, Option<String>), String> {
                let sum = fuck_core::compress_cb(&inputs, &out, Some(fmt), pw.as_deref(), strat, None, &mut cb)?;
                let view = build_view(&out, pw.as_deref())?;
                let saved = if sum.raw_bytes > 0 {
                    (1.0 - sum.out_bytes as f64 / sum.raw_bytes as f64) * 100.0
                } else {
                    0.0
                };
                let line = format!(
                    "已完成 · {} 个文件 · {} → {} · 省 {:.1}% · 用时 {} s{}",
                    sum.files,
                    human(sum.raw_bytes),
                    human(sum.out_bytes),
                    saved,
                    (sum.elapsed_ms as f64 / 1000.0 * 10.0).round() / 10.0,
                    if sum.encrypted { " · 已加密" } else { "" }
                );
                Ok((view, line, pw.clone()))
            })();
            let _ = tx.send(TaskOut::Compressed(res));
            ctx2.request_repaint();
        });
    }

    /// Start decoding the whole archive into a cached in-memory reader (for instant previews).
    fn spawn_reader(&mut self, ctx: &egui::Context) {
        if self.reader_loading {
            return;
        }
        let Some(a) = &self.archive else { return };
        let path = a.path.clone();
        let pw = self.archive_pw.clone();
        let gen = self.archive_gen;
        self.reader_loading = true;
        self.reader_failed = false;
        let tx = self.tx.clone();
        let ctx2 = ctx.clone();
        std::thread::spawn(move || {
            let res = fuck_core::ArchiveReader::open(&path, pw.as_deref()).map(|r| Arc::new(Mutex::new(r)));
            let _ = tx.send(TaskOut::Reader(gen, res));
            ctx2.request_repaint();
        });
    }

    fn reset_preview(&mut self) {
        self.preview_gen = self.preview_gen.wrapping_add(1);
        self.cancel_preview();
        self.preview_prog = (0, 0);
        self.preview_state = PreviewState::Empty;
    }

    /// Stop the running preview decode thread (if any) without touching the preview state.
    fn cancel_preview(&mut self) {
        if let Some(t) = self.preview_cancel.take() {
            t.store(true, Ordering::Relaxed);
        }
    }

    fn poll_tasks(&mut self, ctx: &egui::Context) {
        while let Ok(out) = self.rx.try_recv() {
            if !matches!(
                out,
                TaskOut::Preview(_)
                    | TaskOut::Reader(..)
                    | TaskOut::Progress(..)
                    | TaskOut::PreviewProg(..)
                    | TaskOut::PreviewNote(..)
            ) {
                self.active = self.active.saturating_sub(1);
                if self.active == 0 {
                    self.progress = (0, 0);
                }
            }
            match out {
                TaskOut::Progress(d, t) => {
                    self.progress = (d, t);
                }
                TaskOut::PreviewProg(gen, row, done, target) => {
                    if gen == self.preview_gen && self.selected == Some(row) {
                        self.preview_prog = (done, target);
                    }
                }
                TaskOut::PreviewNote(gen, row, msg) => {
                    if gen == self.preview_gen && self.selected == Some(row) {
                        self.preview_state = PreviewState::Note(msg);
                    }
                }
                TaskOut::Reader(gen, res) => {
                    if gen == self.archive_gen {
                        self.reader_loading = false;
                        match res {
                            Ok(rd) => {
                                self.reader = Some(rd);
                                self.reader_failed = false;
                            }
                            Err(_) => {
                                self.reader_failed = true;
                            }
                        }
                        if self.selected.is_some() {
                            self.on_selection_changed(ctx);
                        }
                    }
                }
                TaskOut::Preview(Ok((gen, row, real_size, complete, bytes))) => {
                    if gen == self.preview_gen && self.selected == Some(row) {
                        let name = self
                            .archive
                            .as_ref()
                            .and_then(|a| a.rows.get(row).map(|r| r.name.clone()))
                            .unwrap_or_default();
                        self.preview_state = make_preview(ctx, &name, real_size, complete, bytes);
                    }
                }
                TaskOut::Preview(Err((gen, row, e))) => {
                    if gen == self.preview_gen && self.selected == Some(row) {
                        self.preview_state = PreviewState::Error(friendly_error(&e));
                    }
                }
                TaskOut::Listed(Ok(v)) => {
                    self.status = view_status(&v);
                    self.archive = Some(v);
                    self.selected = None;
                    self.cwd.clear();
                    self.pv_show = false;
                    self.pending_open = None;
                    self.archive_gen = self.archive_gen.wrapping_add(1);
                    self.reader = None;
                    self.reader_loading = false;
                    self.reset_preview();
                    self.spawn_reader(ctx);
                }
                TaskOut::Listed(Err(e)) => {
                    let l = e.to_lowercase();
                    if l.contains("wrong password") || l.contains("password required") {
                        self.archive_pw = None;
                        if let Some(path) = self.pending_open.clone() {
                            let wrong = l.contains("wrong password");
                            self.status = format!("{}，请重新输入密码", file_name_of(&path));
                            if let Modal::Password(d) = &mut self.modal {
                                d.input.clear();
                                d.err = Some(if wrong { "密码错误，请重试".into() } else { "需要输入密码".into() });
                            } else {
                                self.modal = Modal::Password(PasswordDialog {
                                    prompt: format!("「{}」已加密，请输入密码：", file_name_of(&path)),
                                    input: String::new(),
                                    err: Some(if wrong { "密码错误，请重试".into() } else { "需要输入密码".into() }),
                                    action: Pending::List(path),
                                });
                            }
                        } else {
                            self.modal = Modal::Message {
                                title: "需要密码".into(),
                                text: friendly_error(&e),
                            };
                        }
                    } else {
                        let msg = friendly_error(&e);
                        self.status = format!("打开失败：{}", msg);
                        self.modal = Modal::Message {
                            title: "打不开这个压缩包".into(),
                            text: detail_msg(&msg, &e),
                        };
                    }
                }
                TaskOut::Compressed(Ok((v, line, pw))) => {
                    self.status = line;
                    self.archive_pw = pw;
                    self.last_done_dir = v.path.parent().map(|p| p.to_path_buf());
                    self.archive = Some(v);
                    self.selected = None;
                    self.cwd.clear();
                    self.pv_show = false;
                    self.archive_gen = self.archive_gen.wrapping_add(1);
                    self.reader = None;
                    self.reader_loading = false;
                    self.reset_preview();
                    self.spawn_reader(ctx);
                }
                TaskOut::Compressed(Err(e)) => {
                    let msg = friendly_error(&e);
                    self.status = format!("压缩失败：{}", msg);
                    self.modal = Modal::Message {
                        title: "压缩失败".into(),
                        text: detail_msg(&msg, &e),
                    };
                }
                TaskOut::Extracted(Ok((m, dir))) => {
                    self.status = m;
                    self.last_done_dir = Some(dir);
                }
                TaskOut::Extracted(Err(e)) => {
                    let msg = friendly_error(&e);
                    self.status = format!("解压失败：{}", msg);
                    self.modal = Modal::Message {
                        title: "解压失败".into(),
                        text: detail_msg(&msg, &e),
                    };
                }
                TaskOut::Opened(Ok((msg, path))) => {
                    self.status = msg;
                    self.last_opened = Some(path);
                }
                TaskOut::Opened(Err(e)) => {
                    let m = friendly_error(&e);
                    self.status = format!("打开失败：{}", m);
                    self.modal = Modal::Message {
                        title: "无法打开文件".into(),
                        text: detail_msg(&m, &e),
                    };
                }
                TaskOut::Tested(Ok(m)) => self.status = m,
                TaskOut::Tested(Err(e)) => {
                    self.status = e.clone();
                    self.modal = Modal::Message {
                        title: "测试结果".into(),
                        text: e,
                    };
                }
            }
        }
    }
}

impl eframe::App for FuckApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // automation: capture screenshot replies
        let shot_img = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(img) = shot_img {
            if let Some(path) = self.pending_shot.take() {
                match save_png(&path, &img) {
                    Ok(()) => {
                        if let Some(d) = &self.auto_dir {
                            auto_log(d, &format!("SHOT {}", path.display()));
                        }
                    }
                    Err(e) => {
                        if let Some(d) = &self.auto_dir {
                            auto_log(d, &format!("SHOT_ERR {}", e));
                        }
                    }
                }
            }
        }
        self.poll_auto(ctx);
        self.poll_tasks(ctx);
        if matches!(self.preview_state, PreviewState::Loading) {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }

        // drag & drop
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect()
        });
        if !dropped.is_empty() {
            if dropped.len() == 1 && dropped[0].is_file() && looks_like_archive(&dropped[0]) {
                self.begin_open(ctx, dropped[0].clone(), None);
            } else {
                self.open_compress_dialog(dropped);
            }
        }
        // drag hover overlay
        let hovering = ctx.input(|i| !i.raw.hovered_files.is_empty());
        if hovering {
            let r = ctx.screen_rect();
            let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("dnd_overlay")));
            p.rect_filled(r, CornerRadius::ZERO, Color32::from_rgba_unmultiplied(31, 95, 191, 56));
            p.text(
                r.center(),
                Align2::CENTER_CENTER,
                "松开鼠标：压缩包将直接打开，其他文件/文件夹将新建压缩包",
                font(18.0),
                C_BLUE,
            );
            ctx.request_repaint();
        }
        // keep native window title in sync with the open archive
        let want_title = match &self.archive {
            Some(a) => format!("Fuck压缩 — {}", a.file_name()),
            None => "Fuck压缩".to_string(),
        };
        if want_title != self.last_title {
            self.last_title = want_title.clone();
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(want_title));
        }

        // ---------------- blue bar ----------------
        let mut act: Option<MenuAct> = None;
        egui::TopBottomPanel::top("bluebar")
            .frame(egui::Frame::new().fill(C_BLUE))
            .show(ctx, |ui| {
                let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 34.0), Sense::hover());
                let p = ui.painter();
                let lr = Rect::from_min_size(rect.left_center() + Vec2::new(12.0, -9.0), Vec2::splat(18.0));
                p.rect_filled(lr, CornerRadius::same(4), Color32::from_white_alpha(50));
                p.text(lr.center(), Align2::CENTER_CENTER, "F", font(11.0), Color32::WHITE);
                let title = match &self.archive {
                    Some(a) => format!("Fuck压缩 — {}", a.file_name()),
                    None => "Fuck压缩".to_string(),
                };
                p.text(
                    Pos2::new(rect.left() + 38.0, rect.center().y),
                    Align2::LEFT_CENTER,
                    title,
                    font(12.5),
                    Color32::WHITE,
                );
                p.text(
                    Pos2::new(rect.right() - 12.0, rect.center().y),
                    Align2::RIGHT_CENTER,
                    "v0.4.0 · 自研引擎 FCM · LZC · BCJ",
                    font(11.5),
                    Color32::from_white_alpha(220),
                );
            });

        // ---------------- menu row ----------------
        let has_arc = self.archive.is_some();
        let busy = self.busy();
        egui::TopBottomPanel::top("menubar")
            .frame(
                egui::Frame::new()
                    .fill(C_PANEL)
                    .inner_margin(egui::Margin::symmetric(8, 3))
                    .stroke(Stroke::new(1.0_f32, C_LINE)),
            )
            .show(ctx, |ui| {
                egui::MenuBar::new().ui(ui, |ui| {
                    ui.menu_button("文件", |ui| {
                        if ui.button("打开压缩包…").clicked() {
                            act = Some(MenuAct::OpenArchive);
                            ui.close();
                        }
                        ui.separator();
                        if ui.add_enabled(!busy, egui::Button::new("压缩文件…")).clicked() {
                            act = Some(MenuAct::AddFiles);
                            ui.close();
                        }
                        if ui.add_enabled(!busy, egui::Button::new("压缩文件夹…")).clicked() {
                            act = Some(MenuAct::AddFolder);
                            ui.close();
                        }
                        ui.separator();
                        if ui.button("退出").clicked() {
                            act = Some(MenuAct::Quit);
                            ui.close();
                        }
                    });
                    ui.menu_button("压缩", |ui| {
                        if ui.add_enabled(!busy, egui::Button::new("新建压缩包…")).clicked() {
                            act = Some(MenuAct::AddCompress);
                            ui.close();
                        }
                        if ui.add_enabled(has_arc && !busy, egui::Button::new("解压到…")).clicked() {
                            act = Some(MenuAct::Extract);
                            ui.close();
                        }
                        if ui.add_enabled(has_arc && !busy, egui::Button::new("解压到当前目录")).clicked() {
                            act = Some(MenuAct::ExtractHere);
                            ui.close();
                        }
                        ui.separator();
                        if ui.add_enabled(has_arc && !busy, egui::Button::new("测试压缩包")).clicked() {
                            act = Some(MenuAct::Test);
                            ui.close();
                        }
                    });
                    ui.menu_button("查看", |ui| {
                        if ui.add_enabled(has_arc, egui::Button::new("刷新")).clicked() {
                            act = Some(MenuAct::Refresh);
                            ui.close();
                        }
                        if ui.add_enabled(has_arc, egui::Button::new("压缩报告")).clicked() {
                            act = Some(MenuAct::Report);
                            ui.close();
                        }
                        if ui.add_enabled(has_arc, egui::Button::new(if self.pv_show { "隐藏预览面板" } else { "显示预览面板" })).clicked() {
                            act = Some(MenuAct::TogglePreview);
                            ui.close();
                        }
                        ui.separator();
                        let has_sel_file = self
                            .selected
                            .and_then(|i| self.archive.as_ref().and_then(|a| a.rows.get(i)).map(|r| !r.is_dir))
                            .unwrap_or(false);
                        if ui.add_enabled(has_sel_file && !busy, egui::Button::new("用默认程序打开")).clicked() {
                            act = Some(MenuAct::OpenDefault);
                            ui.close();
                        }
                        if ui.add_enabled(has_sel_file && !busy, egui::Button::new("打开方式…")).clicked() {
                            act = Some(MenuAct::OpenAs);
                            ui.close();
                        }
                        ui.separator();
                        if ui.add_enabled(has_arc, egui::Button::new("清空列表")).clicked() {
                            act = Some(MenuAct::Clear);
                            ui.close();
                        }
                    });
                    ui.menu_button("工具", |ui| {
                        if ui.add_enabled(has_arc, egui::Button::new("打开压缩包所在文件夹")).clicked() {
                            act = Some(MenuAct::OpenFolder);
                            ui.close();
                        }
                        if ui.add_enabled(has_arc, egui::Button::new("清空当前列表")).clicked() {
                            act = Some(MenuAct::Clear);
                            ui.close();
                        }
                    });
                    ui.menu_button("帮助", |ui| {
                        if ui.button("关于 Fuck压缩").clicked() {
                            act = Some(MenuAct::About);
                            ui.close();
                        }
                    });
                });
            });

        // ---------------- toolbar ----------------
        egui::TopBottomPanel::top("toolbar")
            .frame(
                egui::Frame::new()
                    .fill(C_SOFT)
                    .inner_margin(egui::Margin::symmetric(10, 6))
                    .stroke(Stroke::new(1.0_f32, C_LINE)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    if toolbar_btn(ui, TIcon::Cube, "添加压缩", true, !busy) {
                        act = Some(MenuAct::AddCompress);
                    }
                    if toolbar_btn(ui, TIcon::Tray, "解压到…", false, has_arc && !busy) {
                        act = Some(MenuAct::Extract);
                    }
                    if toolbar_btn(ui, TIcon::Tray, "解压到当前", false, has_arc && !busy) {
                        act = Some(MenuAct::ExtractHere);
                    }
                    if toolbar_btn(ui, TIcon::Search, "打开", false, !busy) {
                        act = Some(MenuAct::OpenArchive);
                    }
                    if toolbar_btn(ui, TIcon::Up, "上一级", false, has_arc && !self.cwd.is_empty()) {
                        act = Some(MenuAct::GoUp);
                    }
                    toolbar_sep(ui);
                    if toolbar_btn(ui, TIcon::Trash, "清空", false, has_arc) {
                        act = Some(MenuAct::Clear);
                    }
                    if toolbar_btn(ui, TIcon::Report, "压缩报告", false, has_arc) {
                        act = Some(MenuAct::Report);
                    }
                    if toolbar_btn(ui, TIcon::Eye, if self.pv_show { "隐藏预览" } else { "显示预览" }, false, has_arc) {
                        act = Some(MenuAct::TogglePreview);
                    }
                    toolbar_sep(ui);
                    if toolbar_btn(ui, TIcon::Check, "测试", false, has_arc && !busy) {
                        act = Some(MenuAct::Test);
                    }
                });
            });

        // ---------------- path bar (folder-style breadcrumb) ----------------
        let mut nav_to: Option<usize> = None;
        egui::TopBottomPanel::top("pathbar")
            .frame(
                egui::Frame::new()
                    .fill(C_PANEL)
                    .inner_margin(egui::Margin::symmetric(14, 4))
                    .stroke(Stroke::new(1.0_f32, C_LINE)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.label(egui::RichText::new("位置：").size(12.5).color(C_MUTED));
                    match &self.archive {
                        Some(a) => {
                            egui::Frame::new()
                                .fill(C_PILL_BG)
                                .stroke(Stroke::new(1.0_f32, C_PILL_LINE))
                                .corner_radius(CornerRadius::same(5))
                                .inner_margin(egui::Margin::symmetric(8, 3))
                                .show(ui, |ui| {
                                    if ui
                                        .add(
                                            egui::Label::new(
                                                egui::RichText::new(format!("此电脑 › {}", a.file_name()))
                                                    .size(12.5)
                                                    .color(C_PILL_FG),
                                            )
                                            .sense(Sense::click()),
                                        )
                                        .clicked()
                                    {
                                        nav_to = Some(0);
                                    }
                                });
                            for (d, seg) in self.cwd.iter().enumerate() {
                                ui.label(egui::RichText::new("›").size(12.5).color(C_MUTED));
                                if ui
                                    .add(
                                        egui::Button::new(
                                            egui::RichText::new(seg).size(12.5).color(C_PILL_FG),
                                        )
                                        .frame(false),
                                    )
                                    .on_hover_text("回到这一层")
                                    .clicked()
                                {
                                    nav_to = Some(d + 1);
                                }
                            }
                        }
                        None => {
                            egui::Frame::new()
                                .fill(C_PILL_BG)
                                .stroke(Stroke::new(1.0_f32, C_PILL_LINE))
                                .corner_radius(CornerRadius::same(5))
                                .inner_margin(egui::Margin::symmetric(8, 3))
                                .show(ui, |ui| {
                                    ui.label(egui::RichText::new("此电脑").size(12.5).color(C_PILL_FG));
                                });
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if let Some(a) = &self.archive {
                            ui.label(
                                egui::RichText::new(format!("{} 个文件 · {} 个文件夹", a.files, a.dirs))
                                    .size(12.0)
                                    .color(C_MUTED),
                            );
                        }
                    });
                });
            });
        if let Some(n) = nav_to {
            if n != self.cwd.len() {
                self.cwd.truncate(n);
                self.selected = None;
                self.reset_preview();
                self.pv_show = false;
            }
        }

        // ---------------- status bar ----------------
        let mut open_dir_clicked = false;
        egui::TopBottomPanel::bottom("statusbar")
            .frame(
                egui::Frame::new()
                    .fill(C_SOFT)
                    .inner_margin(egui::Margin::symmetric(14, 5))
                    .stroke(Stroke::new(1.0_f32, C_LINE)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    // progress bar 170x8
                    let (r, _) = ui.allocate_exact_size(Vec2::new(170.0, 12.0), Sense::hover());
                    let p = ui.painter();
                    let bar = Rect::from_min_size(Pos2::new(r.left(), r.center().y - 4.0), Vec2::new(170.0, 8.0));
                    p.rect_filled(bar, CornerRadius::same(4), Color32::from_rgb(0xd8, 0xe0, 0xe7));
                    let (pdone, ptotal) = self.progress;
                    if busy && ptotal > 0 {
                        let frac = (pdone as f32 / ptotal as f32).clamp(0.0, 1.0);
                        let w = (bar.width() * frac).max(0.0);
                        if w > 0.5 {
                            p.rect_filled(Rect::from_min_size(bar.min, Vec2::new(w, bar.height())), CornerRadius::same(4), C_BLUE);
                        }
                    } else if busy {
                        let t = self.started.elapsed().as_secs_f32();
                        let phase = (t * 0.6).fract();
                        let seg_w = 56.0_f32;
                        let x = bar.left() + (bar.width() + seg_w) * phase - seg_w;
                        let clip = Rect::from_min_max(Pos2::new(bar.left(), bar.top()), Pos2::new(bar.right(), bar.bottom()));
                        let fr = Rect::from_min_max(Pos2::new(x, bar.top()), Pos2::new(x + seg_w, bar.bottom())).intersect(clip);
                        if fr.is_positive() {
                            p.rect_filled(fr, CornerRadius::same(4), C_BLUE);
                        }
                    } else if self.archive.is_some() {
                        p.rect_filled(bar, CornerRadius::same(4), C_BLUE);
                    }
                    let secs = self.started.elapsed().as_secs_f32();
                    let text = if busy {
                        if ptotal > 0 {
                            let pct = (pdone as f64 / ptotal as f64 * 100.0).clamp(0.0, 100.0);
                            let speed = if secs > 0.05 { pdone as f64 / secs as f64 } else { 0.0 };
                            let eta = if speed > 1.0 { ptotal.saturating_sub(pdone) as f64 / speed } else { 0.0 };
                            let st = self.status.trim_end_matches('…').trim();
                            format!(
                                "{} · {:.0}% · {} / {} · 已用 {:.1} 秒 · 约剩 {:.0} 秒",
                                st,
                                pct,
                                human(pdone),
                                human(ptotal),
                                secs,
                                eta
                            )
                        } else {
                            format!("{}  {:.1} 秒", self.status, secs)
                        }
                    } else {
                        self.status.clone()
                    };
                    ui.add_space(2.0);
                    ui.label(egui::RichText::new(text).size(12.0).color(C_FG));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            egui::RichText::new("v0.4.0 · FCM · LZC · BCJ")
                                .size(11.5)
                                .color(C_MUTED),
                        );
                        if let Some(dir) = &self.last_done_dir {
                            let dir = dir.clone();
                            if ui
                                .add(
                                    egui::Button::new(egui::RichText::new("打开文件夹").size(12.0).color(C_BLUE))
                                        .fill(C_PANEL)
                                        .stroke(Stroke::new(1.0_f32, C_PILL_LINE))
                                        .corner_radius(CornerRadius::same(4)),
                                )
                                .clicked()
                            {
                                let _ = open_dir_in_file_manager(&dir);
                                open_dir_clicked = true;
                            }
                        }
                    });
                });
            });
        let _ = open_dir_clicked;

        // ---------------- keyboard navigation (folder style) ----------------
        if matches!(self.modal, Modal::None) && self.archive.is_some() && !ctx.wants_keyboard_input() {
            let (back, alt_left, enter) = ctx.input(|i| {
                (
                    i.key_pressed(egui::Key::Backspace),
                    i.modifiers.alt && i.key_pressed(egui::Key::ArrowLeft),
                    i.key_pressed(egui::Key::Enter),
                )
            });
            if back || alt_left {
                self.go_up();
            }
            if enter {
                self.activate_selected(ctx);
            }
        }

        // ---------------- central ----------------
        let view_rows = match &self.archive {
            Some(a) => build_view_rows(a, &self.cwd),
            None => Vec::new(),
        };
        let prev_sel_before = self.selected;
        let mut open_req: Option<usize> = None;
        let mut pv_act = PreviewAct::default();
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(C_PANEL))
            .show(ctx, |ui| {
                if let Some(a) = &self.archive {
                    let total = ui.available_size();
                    let show_pv = self.pv_show;
                    let pv_w = if show_pv { 340.0_f32.min((total.x * 0.42).max(260.0)) } else { 0.0 };
                    let table_w = (total.x - pv_w).max(300.0);
                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                    ui.horizontal_top(|ui| {
                        ui.allocate_ui_with_layout(
                            Vec2::new(table_w, total.y),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                ui.set_width(table_w);
                                draw_table(ui, a, &view_rows, &mut self.selected, &mut open_req);
                            },
                        );
                        if show_pv {
                            let (rect, _) = ui.allocate_exact_size(Vec2::new(pv_w, total.y), Sense::hover());
                            let p = ui.painter().clone();
                            p.line_segment(
                                [rect.left_top(), rect.left_bottom()],
                                Stroke::new(1.0_f32, C_LINE),
                            );
                            let inner = Rect::from_min_max(
                                Pos2::new(rect.left() + 12.0, rect.top() + 10.0),
                                Pos2::new(rect.right() - 12.0, rect.bottom() - 8.0),
                            );
                            let mut child = ui.new_child(
                                egui::UiBuilder::new()
                                    .max_rect(inner)
                                    .layout(egui::Layout::top_down(egui::Align::Min)),
                            );
                            draw_preview(&mut child, a, self.selected, &self.preview_state, &mut pv_act, self.preview_prog);
                        }
                    });
                } else {
                    draw_empty_state(ui, &mut act);
                }
            });
        if let Some(vi) = open_req {
            if let Some(vr) = view_rows.get(vi).cloned() {
                if vr.is_up {
                    self.go_up();
                } else if vr.is_dir {
                    self.cwd.push(vr.name.clone());
                    self.selected = None;
                    self.reset_preview();
                    self.pv_show = false;
                    self.status = format!("当前目录：/{}", self.cwd.join("/"));
                } else if let Some(i) = vr.idx {
                    self.selected = Some(i);
                    self.on_selection_changed(ctx);
                    self.open_entry_with_system(ctx, i, LaunchKind::Default);
                }
            }
        } else if self.selected != prev_sel_before {
            self.on_selection_changed(ctx);
        }
        if pv_act.open_default || pv_act.open_as {
            if let Some(i) = self.selected {
                let kind = if pv_act.open_default { LaunchKind::Default } else { LaunchKind::OpenAs };
                self.open_entry_with_system(ctx, i, kind);
            }
        } else if pv_act.save_as {
            self.save_entry_as_dialog(ctx);
        }

        // ---------------- menu actions ----------------
        if let Some(a) = act {
            match a {
                MenuAct::OpenArchive => {
                    if let Some(p) = rfd::FileDialog::new()
                        .set_title("打开压缩包")
                        .add_filter("压缩包", &["fuck", "zip", "tar", "tgz", "gz"])
                        .add_filter("所有文件", &["*"])
                        .pick_file()
                    {
                        self.begin_open(ctx, p, None);
                    }
                }
                MenuAct::AddCompress => {
                    self.modal = Modal::PickInput;
                }
                MenuAct::AddFiles => {
                    if let Some(files) = rfd::FileDialog::new()
                        .set_title("选择要压缩的文件（可多选）")
                        .pick_files()
                    {
                        self.open_compress_dialog(files);
                    }
                }
                MenuAct::AddFolder => {
                    let picked = rfd::FileDialog::new()
                        .set_title("选择要压缩的文件夹（可多选）")
                        .pick_folders()
                        .or_else(|| {
                            rfd::FileDialog::new()
                                .set_title("选择要压缩的文件夹")
                                .pick_folder()
                                .map(|d| vec![d])
                        });
                    if let Some(dirs) = picked {
                        self.open_compress_dialog(dirs);
                    }
                }
                MenuAct::Extract => {
                    if self.busy() {
                        self.status = "有任务正在进行中，请稍候…".to_string();
                    } else if let Some(a) = self.archive.clone() {
                        self.begin_extract_flow(ctx, a.path.clone());
                    } else if let Some(p) = rfd::FileDialog::new()
                        .set_title("选择要解压的压缩包")
                        .pick_file()
                    {
                        self.begin_extract_flow(ctx, p);
                    }
                }
                MenuAct::ExtractHere => {
                    if let Some(a) = self.archive.clone() {
                        let dest = self.default_extract_dir(&a.path);
                        self.extract_here(ctx, dest);
                    }
                }
                MenuAct::Test => {
                    if self.busy() {
                        self.status = "有任务正在进行中，请稍候…".to_string();
                    } else if let Some(a) = self.archive.clone() {
                        let pw = self.archive_pw.clone();
                        self.begin_test(ctx, a.path.clone(), pw);
                    }
                }
                MenuAct::Refresh => {
                    if let Some(a) = self.archive.clone() {
                        let pw = self.archive_pw.clone();
                        self.begin_open(ctx, a.path.clone(), pw);
                    }
                }
                MenuAct::Report => {
                    if let Some(a) = self.archive.clone() {
                        self.modal = Modal::Info(build_report(&a));
                    }
                }
                MenuAct::TogglePreview => {
                    self.pv_show = !self.pv_show;
                    if self.pv_show && self.selected.is_none() {
                        if let Some(a) = &self.archive {
                            if let Some(i) = a.rows.iter().position(|r| !r.is_dir) {
                                self.selected = Some(i);
                            }
                        }
                        let prev = self.selected;
                        self.on_selection_changed(ctx);
                        let _ = prev;
                    }
                }
                MenuAct::OpenFolder => {
                    let dir = self.archive.as_ref().and_then(|a| a.path.parent().map(|p| p.to_path_buf()));
                    if let Some(dir) = dir {
                        if let Err(e) = open_dir_in_file_manager(&dir) {
                            self.status = format!("无法打开文件夹：{}", e);
                        }
                    }
                }
                MenuAct::OpenDefault => {
                    if let Some(i) = self.selected {
                        self.open_entry_with_system(ctx, i, LaunchKind::Default);
                    }
                }
                MenuAct::OpenAs => {
                    if let Some(i) = self.selected {
                        self.open_entry_with_system(ctx, i, LaunchKind::OpenAs);
                    }
                }
                MenuAct::GoUp => self.go_up(),
                MenuAct::Clear => {
                    self.archive = None;
                    self.archive_pw = None;
                    self.selected = None;
                    self.cwd.clear();
                    self.pv_show = false;
                    self.archive_gen = self.archive_gen.wrapping_add(1);
                    self.reader = None;
                    self.reader_loading = false;
                    self.reader_failed = false;
                    self.reset_preview();
                    self.last_done_dir = None;
                    self.last_opened = None;
                    self.status = "就绪 · 拖入文件或文件夹开始压缩，或用「文件 → 打开压缩包」".to_string();
                }
                MenuAct::About => {
                    self.modal = Modal::Message {
                        title: "关于 Fuck压缩".into(),
                        text: "Fuck压缩 v0.4.0\n自研压缩引擎：FCM 上下文混合 · LZC · BCJ · DEFLATE\n容器：.fuck（原生，分段 payload）· zip · tar · tar.gz\n加密：XChaCha20-Poly1305 + Argon2id".into(),
                    };
                }
                MenuAct::Quit => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }

        self.draw_modals(ctx);

        // automation: honour pending screenshot request
        if let Some(ctl) = &self.auto_dir {
            if self.pending_shot.is_none() {
                if let Some(name) = self.shot_req.take() {
                    // A minimized (0×0) window makes eframe's glow backend read a 0-width
                    // framebuffer → panic("chunk size must be non-zero") → abort. Skip instead.
                    let unusable = ctx.input(|i| {
                        let vp = i.viewport();
                        vp.minimized.unwrap_or(false)
                            || vp.inner_rect
                                .map(|r| r.width() <= 0.0 || r.height() <= 0.0)
                                .unwrap_or(false)
                    });
                    if unusable {
                        auto_log(ctl, &format!("SHOT_ERR window minimized/zero-sized, screenshot skipped: {}", name));
                    } else {
                        let p = if Path::new(&name).is_absolute() { PathBuf::from(&name) } else { ctl.join(&name) };
                        self.pending_shot = Some(p);
                        ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::new(0u8)));
                    }
                }
            }
            ctx.request_repaint_after(Duration::from_millis(50));
        }

        if self.busy() {
            ctx.request_repaint_after(Duration::from_millis(60));
        }
    }
}

impl FuckApp {
    fn state_line(&self) -> String {
        let archive = self.archive.as_ref().map(|a| a.file_name()).unwrap_or_else(|| "-".into());
        let rows = self.archive.as_ref().map(|a| a.rows.len()).unwrap_or(0);
        let modal = match &self.modal {
            Modal::None => "none".to_string(),
            Modal::PickInput => "pick".to_string(),
            Modal::Compress(_) => "compress".to_string(),
            Modal::Password(_) => "password".to_string(),
            Modal::Message { title, .. } => format!("message({})", title.replace(' ', "_")),
            Modal::Info(_) => "info".to_string(),
        };
        let preview = match &self.preview_state {
            PreviewState::Empty => "empty".to_string(),
            PreviewState::Loading => "loading".to_string(),
            PreviewState::Text { text, enc, truncated } => format!(
                "text({},{},{}{})",
                enc,
                text.chars().count(),
                text.len(),
                if *truncated { ",truncated" } else { "" }
            ),
            PreviewState::Hex { shown, total, .. } => format!("hex({}/{})", shown, total),
            PreviewState::Image { w, h, .. } => format!("image({}x{})", w, h),
            PreviewState::Dir { children } => format!("dir({})", children),
            PreviewState::TooBig(n) => format!("toobig({})", n),
            PreviewState::Note(m) => format!("note({})", m.chars().take(40).collect::<String>()),
            PreviewState::Error(e) => format!("error({})", e.replace('\n', " ")),
        };
        let cwd = if self.cwd.is_empty() { "/".to_string() } else { self.cwd.join("/") };
        format!(
            "STATE archive={} rows={} cwd={} selected={:?} modal={} preview={} running={} progress={}/{} opened={} status={}",
            archive,
            rows,
            cwd,
            self.selected,
            modal,
            preview,
            self.busy(),
            self.progress.0,
            self.progress.1,
            self.last_opened.clone().unwrap_or_else(|| "-".into()),
            self.status.replace('\n', " ")
        )
    }

    /// Automation driver: reads appended lines from <FUCK_GUI_CTL>/cmd.txt and logs to log.txt.
    /// Tolerant: byte-offset based; a truncated/rewritten file restarts from 0; only complete
    /// newline-terminated lines are executed; UTF-8 BOM and non-UTF-8 bytes are tolerated.
    fn poll_auto(&mut self, ctx: &egui::Context) {
        let Some(dir) = self.auto_dir.clone() else { return };
        let cmd_path = dir.join("cmd.txt");
        let Ok(data) = std::fs::read(&cmd_path) else { return };
        if (data.len() as u64) < self.auto_off {
            self.auto_off = 0;
            auto_log(&dir, "INFO cmd.txt reset/truncated; offset reset to 0");
        }
        let start = self.auto_off as usize;
        let rest = &data[start..];
        let Some(nl) = rest.iter().rposition(|&b| b == b'\n') else { return };
        let chunk = &rest[..=nl];
        self.auto_off = (start + nl + 1) as u64;
        let text = String::from_utf8_lossy(chunk);
        let text = text.trim_start_matches('\u{feff}');
        let lines: Vec<String> = text.lines().map(|l| l.to_string()).collect();
        for line in lines {
            let line = line.trim_end_matches('\r').trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            auto_log(&dir, &format!("CMD {}", line));
            self.auto_exec(ctx, &dir, line);
            auto_log(&dir, &self.state_line());
        }
    }

    fn auto_exec(&mut self, ctx: &egui::Context, dir: &Path, line: &str) {
        let parts: Vec<&str> = line.split('|').map(|x| x.trim()).collect();
        match parts[0] {
            "open" if parts.len() >= 2 => {
                self.archive_pw = None;
                self.begin_open(ctx, PathBuf::from(parts[1]), None);
            }
            "select" if parts.len() >= 2 => {
                if let Ok(i) = parts[1].parse::<usize>() {
                    let ok = self.archive.as_ref().map(|a| i < a.rows.len()).unwrap_or(false);
                    if ok {
                        self.selected = Some(i);
                        self.on_selection_changed(ctx);
                    } else {
                        auto_log(dir, "ERR select out of range");
                    }
                }
            }
            "add" => {
                let inputs: Vec<PathBuf> = parts[1..].iter().filter(|x| !x.is_empty()).map(PathBuf::from).collect();
                if inputs.is_empty() {
                    auto_log(dir, "ERR add needs paths");
                } else {
                    self.open_compress_dialog(inputs);
                }
            }
            "fmt" if parts.len() >= 2 => {
                if let Modal::Compress(d) = &mut self.modal {
                    if let Ok(v) = parts[1].parse::<usize>() {
                        if v <= 2 {
                            let prev = d.fmt_idx;
                            d.fmt_idx = v;
                            if prev != v {
                                on_fmt_changed(d, prev);
                            }
                        }
                    }
                }
            }
            "strat" if parts.len() >= 2 => {
                if let Modal::Compress(d) = &mut self.modal {
                    if let Ok(v) = parts[1].parse::<usize>() {
                        if v <= 3 {
                            d.strat_idx = v;
                        }
                    }
                }
            }
            "out" if parts.len() >= 2 => {
                if let Modal::Compress(d) = &mut self.modal {
                    d.out_path = parts[1].to_string();
                    d.confirm_overwrite = false;
                }
            }
            "pw" => {
                if let Modal::Compress(d) = &mut self.modal {
                    match parts.get(1).copied() {
                        Some("on") => d.use_pw = true,
                        Some("off") => d.use_pw = false,
                        Some("set") => {
                            d.use_pw = true;
                            d.pw = parts.get(2).copied().unwrap_or("").to_string();
                            d.pw2 = parts.get(3).copied().unwrap_or("").to_string();
                        }
                        _ => {}
                    }
                }
            }
            "type" => {
                if let Modal::Password(d) = &mut self.modal {
                    d.input = parts.get(1).copied().unwrap_or("").to_string();
                }
            }
            "submit" => {
                if let Modal::Password(d) = std::mem::replace(&mut self.modal, Modal::None) {
                    let pw = d.input.clone();
                    match &d.action {
                        Pending::List(path) => {
                            self.archive_pw = Some(pw.clone());
                            self.begin_open(ctx, path.clone(), Some(pw));
                        }
                        Pending::Extract { archive, dest } => {
                            self.archive_pw = Some(pw.clone());
                            self.spawn_extract(ctx, archive.clone(), dest.clone(), Some(pw));
                        }
                        Pending::Test(path) => {
                            self.archive_pw = Some(pw.clone());
                            self.spawn_test(ctx, path.clone(), Some(pw));
                        }
                    }
                }
            }
            "go" => {
                if self.busy() {
                    auto_log(dir, "ERR busy");
                    if let Modal::Compress(d) = &mut self.modal {
                        d.err = Some("有任务正在进行中，请稍候…".into());
                    }
                } else if let Modal::Compress(d) = std::mem::replace(&mut self.modal, Modal::None) {
                    let mut d = d;
                    match prepare_compress(&mut d) {
                        Ok(()) => self.start_compress(ctx, d),
                        Err(e) => {
                            auto_log(dir, &format!("ERR {}", e));
                            d.err = Some(e);
                            self.modal = Modal::Compress(d);
                        }
                    }
                }
            }
            "cancel" => {
                if matches!(self.modal, Modal::Password(_)) {
                    self.status = "已取消输入密码".to_string();
                }
                self.modal = Modal::None;
            }
            "extract" if parts.len() >= 2 => {
                if self.busy() {
                    auto_log(dir, "ERR busy");
                } else if let Some(a) = self.archive.clone() {
                    let dest = PathBuf::from(parts[1]);
                    if a.encrypted && self.archive_pw.is_none() {
                        self.modal = Modal::Password(PasswordDialog {
                            prompt: format!("「{}」已加密，请输入密码：", a.file_name()),
                            input: String::new(),
                            err: None,
                            action: Pending::Extract { archive: a.path.clone(), dest },
                        });
                    } else {
                        self.spawn_extract(ctx, a.path.clone(), dest, self.archive_pw.clone());
                    }
                }
            }
            "extract-here" => {
                if self.busy() {
                    auto_log(dir, "ERR busy");
                } else if let Some(a) = self.archive.clone() {
                    let dest = self.default_extract_dir(&a.path);
                    if a.encrypted && self.archive_pw.is_none() {
                        self.modal = Modal::Password(PasswordDialog {
                            prompt: format!("「{}」已加密，请输入密码：", a.file_name()),
                            input: String::new(),
                            err: None,
                            action: Pending::Extract { archive: a.path.clone(), dest },
                        });
                    } else {
                        self.spawn_extract(ctx, a.path.clone(), dest, self.archive_pw.clone());
                    }
                }
            }
            "test" => {
                if self.busy() {
                    auto_log(dir, "ERR busy");
                } else if let Some(a) = self.archive.clone() {
                    let pw = self.archive_pw.clone();
                    self.begin_test(ctx, a.path.clone(), pw);
                }
            }
            "refresh" => {
                if let Some(a) = self.archive.clone() {
                    let pw = self.archive_pw.clone();
                    self.begin_open(ctx, a.path.clone(), pw);
                }
            }
            "report" => {
                if let Some(a) = self.archive.clone() {
                    self.modal = Modal::Info(build_report(&a));
                }
            }
            "clear" => {
                self.archive = None;
                self.archive_pw = None;
                self.selected = None;
                self.archive_gen = self.archive_gen.wrapping_add(1);
                self.reader = None;
                self.reader_loading = false;
                self.reader_failed = false;
                self.reset_preview();
                self.last_done_dir = None;
                self.last_opened = None;
                self.status = "就绪 · 拖入文件或文件夹开始压缩，或用「文件 → 打开压缩包」".to_string();
            }
            "resize" if parts.len() >= 3 => {
                if let (Ok(w), Ok(h)) = (parts[1].parse::<f32>(), parts[2].parse::<f32>()) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(Vec2::new(w, h)));
                }
            }
            "cd" => {
                let rel = parts.get(1).copied().unwrap_or("").trim_matches('/');
                let new_cwd: Vec<String> = if rel.is_empty() {
                    Vec::new()
                } else {
                    rel.split('/').filter(|c| !c.is_empty() && *c != ".").map(|c| c.to_string()).collect()
                };
                let exists = new_cwd.is_empty()
                    || self
                        .archive
                        .as_ref()
                        .map(|a| {
                            a.rows.iter().any(|r| {
                                let comps = split_path(&r.name, r.is_dir);
                                comps.len() > new_cwd.len()
                                    && comps[..new_cwd.len()].iter().zip(new_cwd.iter()).all(|(a, b)| a == b)
                            })
                        })
                        .unwrap_or(false);
                if exists {
                    self.cwd = new_cwd;
                    self.selected = None;
                    self.reset_preview();
                    self.pv_show = false;
                    self.status = format!("当前目录：/{}", self.cwd.join("/"));
                } else {
                    auto_log(dir, "ERR no such directory in archive");
                }
            }
            "up" => {
                if self.cwd.pop().is_some() {
                    self.selected = None;
                    self.reset_preview();
                    self.pv_show = false;
                    self.status = format!("当前目录：/{}", self.cwd.join("/"));
                } else {
                    auto_log(dir, "ERR already at archive root");
                }
            }
            "open-default" | "open-as" => {
                let idx = parts
                    .get(1)
                    .and_then(|s| s.parse::<usize>().ok())
                    .or(self.selected);
                let ok = idx
                    .and_then(|i| self.archive.as_ref().and_then(|a| a.rows.get(i)).map(|r| (i, !r.is_dir)));
                match ok {
                    Some((i, true)) => {
                        if self.busy() {
                            auto_log(dir, "ERR busy");
                        } else {
                            self.selected = Some(i);
                            self.on_selection_changed(ctx);
                            let kind = if parts[0] == "open-default" { LaunchKind::Default } else { LaunchKind::OpenAs };
                            self.open_entry_with_system(ctx, i, kind);
                        }
                    }
                    Some((_, false)) => auto_log(dir, "ERR not a file"),
                    _ => auto_log(dir, "ERR no file selected"),
                }
            }
            "saveas" if parts.len() >= 2 => {
                let idx = parts
                    .get(2)
                    .and_then(|s| s.parse::<usize>().ok())
                    .or(self.selected);
                let ok = idx
                    .and_then(|i| self.archive.as_ref().and_then(|a| a.rows.get(i)).map(|r| (i, !r.is_dir)));
                match ok {
                    Some((i, true)) => {
                        if self.busy() {
                            auto_log(dir, "ERR busy");
                        } else {
                            self.spawn_save_entry(ctx, i, PathBuf::from(parts[1]));
                        }
                    }
                    Some((_, false)) => auto_log(dir, "ERR not a file"),
                    _ => auto_log(dir, "ERR no file selected"),
                }
            }
            "screenshot" if parts.len() >= 2 => {
                self.shot_req = Some(parts[1].to_string());
            }
            "enter" => {
                self.activate_selected(ctx);
            }
            "state" => {}
            "quit" => {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            other => {
                auto_log(dir, &format!("ERR unknown command: {}", other));
            }
        }
    }

    fn go_up(&mut self) {
        if self.cwd.pop().is_some() {
            self.selected = None;
            self.reset_preview();
            self.pv_show = false;
            self.status = format!("当前目录：/{}", self.cwd.join("/"));
        }
    }

    /// Enter key: enter the selected folder, or open the selected file with the default app.
    fn activate_selected(&mut self, ctx: &egui::Context) {
        let Some(a) = self.archive.clone() else { return };
        let Some(i) = self.selected else { return };
        let Some(r) = a.rows.get(i) else { return };
        if r.is_dir {
            let comps: Vec<String> = split_path(&r.name, true).into_iter().map(|x| x.to_string()).collect();
            if comps.len() == self.cwd.len() + 1 && comps[..self.cwd.len()] == self.cwd[..] {
                self.cwd.push(comps[self.cwd.len()].clone());
                self.selected = None;
                self.reset_preview();
                self.pv_show = false;
                self.status = format!("当前目录：/{}", self.cwd.join("/"));
            }
        } else {
            self.open_entry_with_system(ctx, i, LaunchKind::Default);
        }
    }

    /// Extract one entry to a temp folder and launch it with the Windows default app
    /// (or the "Open with" dialog).
    fn open_entry_with_system(&mut self, ctx: &egui::Context, row_idx: usize, kind: LaunchKind) {
        if self.busy() {
            self.status = "有任务正在进行中，请稍候…".to_string();
            return;
        }
        let Some(a) = self.archive.clone() else { return };
        let Some(row) = a.rows.get(row_idx).cloned() else { return };
        if row.is_dir {
            return;
        }
        // A preview decode of this entry must not run in parallel with the extraction below
        // (both would spin up read_entry_fast for the same bytes).
        self.reset_preview();
        let short = row.name.rsplit('/').next().unwrap_or(&row.name).to_string();
        let dest = entry_temp_path(&a, &row.name);
        let do_launch = self.auto_dir.is_none() && std::env::var_os("FUCK_GUI_NO_LAUNCH").is_none();
        let pw = self.archive_pw.clone();
        self.active += 1;
        self.progress = (0, 0);
        self.started = Instant::now();
        self.status = format!("正在用系统程序打开 {} …", short);
        let tx = self.tx.clone();
        let ctx2 = ctx.clone();
        std::thread::spawn(move || {
            let txp = tx.clone();
            let ctxp = ctx2.clone();
            let res = (|| -> Result<(String, String), String> {
                // Parallel segment decode on all cores: the single-threaded lazy reader needs
                // ~2 minutes for a 46 MB entry in FCM segments, this takes ~20 s. Progress is
                // monotonic over the whole entry (0 -> file size), never per segment.
                let mut last = std::time::Instant::now();
                let no_cancel = std::sync::atomic::AtomicBool::new(false);
                let bytes = fuck_core::read_entry_fast(&a.path, &row.name, pw.as_deref(), &mut |d, t| {
                    if last.elapsed().as_millis() >= 80 || d >= t {
                        last = std::time::Instant::now();
                        let _ = txp.send(TaskOut::Progress(d, t));
                        ctxp.request_repaint();
                    }
                }, &no_cancel)?
                .ok_or_else(|| "cancelled".to_string())?;
                if let Some(parent) = dest.parent() {
                    std::fs::create_dir_all(parent).map_err(|e| format!("无法创建临时目录：{}", e))?;
                }
                std::fs::write(&dest, &bytes).map_err(|e| format!("无法写入临时文件：{}", e))?;
                if do_launch {
                    match kind {
                        LaunchKind::Default => shell_open_default(&dest)?,
                        LaunchKind::OpenAs => shell_open_as(&dest)?,
                    }
                }
                let msg = match kind {
                    LaunchKind::Default => format!("已用系统默认程序打开：{}", short),
                    #[cfg(windows)]
                    LaunchKind::OpenAs => format!("已打开「打开方式」对话框：{}", short),
                    // Linux has no system "Open with…" dialog: OpenAs == default handler.
                    #[cfg(not(windows))]
                    LaunchKind::OpenAs => format!("已用系统默认程序打开：{}", short),
                };
                Ok((msg, dest.to_string_lossy().to_string()))
            })();
            let _ = tx.send(TaskOut::Opened(res));
            ctx2.request_repaint();
        });
    }

    fn save_entry_as_dialog(&mut self, ctx: &egui::Context) {
        let Some(a) = self.archive.clone() else { return };
        let Some(i) = self.selected else { return };
        let Some(row) = a.rows.get(i).cloned() else { return };
        if row.is_dir || self.busy() {
            return;
        }
        let short = row.name.rsplit('/').next().unwrap_or(&row.name).to_string();
        let Some(dest) = rfd::FileDialog::new()
            .set_title("另存为")
            .set_file_name(&short)
            .save_file()
        else {
            return;
        };
        self.spawn_save_entry(ctx, i, dest);
    }

    fn spawn_save_entry(&mut self, ctx: &egui::Context, row_idx: usize, dest: PathBuf) {
        let Some(a) = self.archive.clone() else { return };
        let Some(row) = a.rows.get(row_idx).cloned() else { return };
        if row.is_dir || self.busy() {
            return;
        }
        self.reset_preview();
        let short = row.name.rsplit('/').next().unwrap_or(&row.name).to_string();
        let pw = self.archive_pw.clone();
        self.active += 1;
        self.progress = (0, 0);
        self.started = Instant::now();
        self.status = format!("正在另存 {} …", short);
        let tx = self.tx.clone();
        let ctx2 = ctx.clone();
        std::thread::spawn(move || {
            let txp = tx.clone();
            let ctxp = ctx2.clone();
            let res = (|| -> Result<(String, String), String> {
                let mut last = std::time::Instant::now();
                let no_cancel = std::sync::atomic::AtomicBool::new(false);
                let bytes = fuck_core::read_entry_fast(&a.path, &row.name, pw.as_deref(), &mut |d, t| {
                    if last.elapsed().as_millis() >= 80 || d >= t {
                        last = std::time::Instant::now();
                        let _ = txp.send(TaskOut::Progress(d, t));
                        ctxp.request_repaint();
                    }
                }, &no_cancel)?
                .ok_or_else(|| "cancelled".to_string())?;
                std::fs::write(&dest, &bytes).map_err(|e| format!("无法写入 {}：{}", dest.display(), e))?;
                Ok((format!("已另存为：{}", dest.display()), dest.to_string_lossy().to_string()))
            })();
            let _ = tx.send(TaskOut::Opened(res));
            ctx2.request_repaint();
        });
    }

    fn on_selection_changed(&mut self, ctx: &egui::Context) {
        let Some(a) = &self.archive else {
            self.reset_preview();
            return;
        };
        let Some(i) = self.selected else {
            self.reset_preview();
            return;
        };
        let Some(row) = a.rows.get(i) else {
            self.reset_preview();
            return;
        };
        self.preview_gen = self.preview_gen.wrapping_add(1);
        let gen = self.preview_gen;
        if row.is_dir {
            if let Some(t) = self.preview_cancel.take() {
                t.store(true, Ordering::Relaxed);
            }
            self.pv_show = false;
            let prefix = if row.name.ends_with('/') {
                row.name.clone()
            } else {
                format!("{}/", row.name)
            };
            let children = a
                .rows
                .iter()
                .filter(|r| r.name.starts_with(&prefix) && r.name.len() > prefix.len())
                .count();
            self.preview_state = PreviewState::Dir { children };
            return;
        }
        self.pv_show = true;
        if row.size > 48 * 1024 * 1024 {
            if let Some(t) = self.preview_cancel.take() {
                t.store(true, Ordering::Relaxed);
            }
            self.preview_state = PreviewState::TooBig(row.size);
            return;
        }
        // reader is ready: read the entry in a background thread (lazy/segmented decode, cached).
        // A token lets a newer selection cancel this decode quickly (the decoded prefix is kept).
        if let Some(rd) = self.reader.clone() {
            self.preview_state = PreviewState::Loading;
            self.preview_prog = (0, 0);
            if let Some(t) = self.preview_cancel.take() {
                t.store(true, Ordering::Relaxed);
            }
            let cancel = Arc::new(AtomicBool::new(false));
            self.preview_cancel = Some(cancel.clone());
            let tx = self.tx.clone();
            let ctx2 = ctx.clone();
            let name = row.name.clone();
            let arch_path = a.path.clone();
            let pw = self.archive_pw.clone();
            std::thread::spawn(move || {
                let ext = Path::new(&name)
                    .extension()
                    .map(|e| e.to_string_lossy().to_lowercase())
                    .unwrap_or_default();
                let is_img = img_ext(&ext);
                // ico is NOT decodable here (no ico decoder): treat it as a binary (hex/Note).
                let previewable = is_img || ext == "svg" || text_ext(&ext);
                // Full bytes are only needed to decode an image; text/hex previews read a prefix
                // and stop decoding as soon as it is available.
                let max_bytes: usize = if is_img { usize::MAX } else { PREVIEW_PREFIX };
                let want: u64 = if is_img { u64::MAX } else { PREVIEW_PREFIX as u64 };
                enum Plan {
                    Note(String),
                    Lazy,
                    Parallel,
                }
                let plan = loop {
                    if cancel.load(Ordering::Relaxed) {
                        break None;
                    }
                    match rd.try_lock() {
                        Ok(mut g) => {
                            let (cost, max_seg) = g.entry_decode_cost_segments(&name, want);
                            if !previewable && cost > 512 * 1024 {
                                let secs = g.entry_decode_eta_secs(&name, want);
                                break Some(Plan::Note(format!(
                                    "此文件是二进制文件，位于 FCM 高压缩段深处：在线预览需先解码约 {}（约 {} 秒）。\n双击列表或点「用默认程序打开」会在后台解码后用系统程序打开；也可点「解压到…」整包解压。",
                                    human(cost),
                                    secs
                                )));
                            }
                            // A prefix still has to be decoded from the start of its FCM segment
                            // (FCM is sequential). Parallel decoding only helps when the work
                            // spans several segments: speedup ≈ cost / max_seg.
                            if cost > PARALLEL_PREVIEW_COST && cost.saturating_mul(2) >= max_seg.saturating_mul(3) {
                                break Some(Plan::Parallel);
                            }
                            break Some(Plan::Lazy);
                        }
                        Err(_) => std::thread::sleep(std::time::Duration::from_millis(15)),
                    }
                };
                let mut last = std::time::Instant::now();
                let msg = match plan {
                    None => None,
                    Some(Plan::Note(text)) => {
                        let _ = tx.send(TaskOut::PreviewNote(gen, i, text));
                        ctx2.request_repaint();
                        None
                    }
                    Some(Plan::Parallel) => {
                        let mut prog_cb = |done: u64, target: u64| {
                            if cancel.load(Ordering::Relaxed) {
                                return;
                            }
                            if last.elapsed().as_millis() >= 80 || done >= target {
                                last = std::time::Instant::now();
                                let _ = tx.send(TaskOut::PreviewProg(gen, i, done, target));
                                ctx2.request_repaint();
                            }
                        };
                        let r = fuck_core::read_entry_fast(&arch_path, &name, pw.as_deref(), &mut prog_cb, &cancel);
                        if cancel.load(Ordering::Relaxed) {
                            None
                        } else {
                            match r {
                                Ok(Some(bytes)) => {
                                    let real = bytes.len() as u64;
                                    Some(TaskOut::Preview(Ok((gen, i, real, true, bytes))))
                                }
                                Ok(None) => None,
                                Err(e) => Some(TaskOut::Preview(Err((gen, i, e)))),
                            }
                        }
                    }
                    Some(Plan::Lazy) => {
                        // wait for the reader lock without blocking cancellation
                        let res = loop {
                            if cancel.load(Ordering::Relaxed) {
                                break None;
                            }
                            match rd.try_lock() {
                                Ok(mut g) => {
                                    let mut prog = |done: usize, target: usize| {
                                        if cancel.load(Ordering::Relaxed) {
                                            return false;
                                        }
                                        if last.elapsed().as_millis() >= 80 || done >= target {
                                            last = std::time::Instant::now();
                                            let _ = tx.send(TaskOut::PreviewProg(
                                                gen, i, done as u64, target as u64,
                                            ));
                                            ctx2.request_repaint();
                                        }
                                        true
                                    };
                                    let mut r = g.preview_entry_cb(&name, max_bytes, &mut prog);
                                    // A non-img_ext entry can still BE an image (magic bytes): a
                                    // truncated prefix would only make the image decoder fail, so
                                    // read the whole entry in that case.
                                    if let Ok(Some(pr)) = &r {
                                        if !pr.complete && max_bytes < usize::MAX && looks_like_image(&pr.bytes) {
                                            r = g.preview_entry_cb(&name, usize::MAX, &mut prog);
                                        }
                                    }
                                    break Some(r);
                                }
                                Err(_) => std::thread::sleep(std::time::Duration::from_millis(15)),
                            }
                        };
                        match res {
                            None => None,
                            Some(Ok(Some(pr))) => Some(TaskOut::Preview(Ok((
                                gen,
                                i,
                                pr.total_size,
                                pr.complete,
                                pr.bytes,
                            )))),
                            Some(Ok(None)) => None, // cancelled; a newer selection owns the UI now
                            Some(Err(e)) => Some(TaskOut::Preview(Err((gen, i, e)))),
                        }
                    }
                };
                if let Some(m) = msg {
                    let _ = tx.send(m);
                    ctx2.request_repaint();
                }
            });
            return;
        }
        // reader still opening: show loading and let TaskOut::Reader re-trigger
        if !self.reader_failed {
            if let Some(t) = self.preview_cancel.take() {
                t.store(true, Ordering::Relaxed);
            }
            self.spawn_reader(ctx);
            self.preview_state = PreviewState::Loading;
            return;
        }
        self.preview_state = PreviewState::Loading;
        let path = a.path.clone();
        let name = row.name.clone();
        let pw = self.archive_pw.clone();
        let tx = self.tx.clone();
        let ctx2 = ctx.clone();
        std::thread::spawn(move || {
            let res = fuck_core::read_entry(&path, &name, pw.as_deref());
            let msg = match res {
                Ok(bytes) => {
                    let real = bytes.len() as u64;
                    TaskOut::Preview(Ok((gen, i, real, true, bytes)))
                }
                Err(e) => TaskOut::Preview(Err((gen, i, e))),
            };
            let _ = tx.send(msg);
            ctx2.request_repaint();
        });
    }

    fn draw_modals(&mut self, ctx: &egui::Context) {
        if !matches!(self.modal, Modal::None) && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.modal = Modal::None;
            return;
        }
        let modal = std::mem::replace(&mut self.modal, Modal::None);
        match modal {
            Modal::None => {}
            Modal::Message { title, text } => {
                let mut close = false;
                egui::Modal::new(egui::Id::new("msg_modal")).show(ctx, |ui| {
                    ui.set_width(380.0);
                    ui.label(egui::RichText::new(&title).size(15.0).strong().color(C_FG));
                    ui.add_space(8.0);
                    ui.label(egui::RichText::new(&text).size(12.5).color(C_FG));
                    ui.add_space(14.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(primary_button("确定")).clicked() {
                            close = true;
                        }
                    });
                });
                if !close {
                    self.modal = Modal::Message { title, text };
                }
            }
            Modal::Info(text) => {
                let mut close = false;
                egui::Modal::new(egui::Id::new("info_modal")).show(ctx, |ui| {
                    ui.set_width(420.0);
                    ui.label(egui::RichText::new("压缩报告").size(15.0).strong().color(C_FG));
                    ui.add_space(8.0);
                    ui.label(egui::RichText::new(&text).size(12.5).color(C_FG));
                    ui.add_space(14.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(primary_button("关闭")).clicked() {
                            close = true;
                        }
                    });
                });
                if !close {
                    self.modal = Modal::Info(text);
                }
            }
            Modal::PickInput => {
                let mut cancel = false;
                let mut do_files = false;
                let mut do_folder = false;
                egui::Modal::new(egui::Id::new("pick_modal")).show(ctx, |ui| {
                    ui.set_width(400.0);
                    ui.label(egui::RichText::new("添加到压缩").size(15.0).strong().color(C_FG));
                    ui.add_space(4.0);
                    ui.label(egui::RichText::new("选择要压缩的内容：").size(12.5).color(C_MUTED));
                    ui.add_space(10.0);
                    let bw = 180.0;
                    ui.horizontal(|ui| {
                        if ui.add(egui::Button::new(egui::RichText::new("📄  选择文件…").color(Color32::WHITE).strong()).fill(C_BLUE).corner_radius(CornerRadius::same(6)).min_size(Vec2::new(bw, 44.0))).clicked() {
                            do_files = true;
                        }
                        if ui.add(egui::Button::new(egui::RichText::new("📁  选择文件夹…").color(C_FG).strong()).fill(Color32::from_rgb(0xea, 0xf1, 0xfb)).stroke(Stroke::new(1.0_f32, C_PILL_LINE)).corner_radius(CornerRadius::same(6)).min_size(Vec2::new(bw, 44.0))).clicked() {
                            do_folder = true;
                        }
                    });
                    ui.add_space(8.0);
                    ui.label(egui::RichText::new("文件可多选；文件夹可多选，也可以直接把文件或文件夹拖进窗口。").size(11.5).color(C_DIM));
                    ui.add_space(10.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("取消").clicked() {
                            cancel = true;
                        }
                    });
                });
                if do_files {
                    if let Some(files) = rfd::FileDialog::new()
                        .set_title("选择要压缩的文件（可多选）")
                        .pick_files()
                    {
                        self.open_compress_dialog(files);
                    }
                } else if do_folder {
                    let picked = rfd::FileDialog::new()
                        .set_title("选择要压缩的文件夹（可多选）")
                        .pick_folders()
                        .or_else(|| {
                            rfd::FileDialog::new()
                                .set_title("选择要压缩的文件夹")
                                .pick_folder()
                                .map(|d| vec![d])
                        });
                    if let Some(dirs) = picked {
                        self.open_compress_dialog(dirs);
                    }
                } else if !cancel {
                    self.modal = Modal::PickInput;
                }
            }
            Modal::Password(mut d) => {
                let mut done = false;
                let mut submit = false;
                egui::Modal::new(egui::Id::new("pw_modal")).show(ctx, |ui| {
                    ui.set_width(360.0);
                    ui.label(egui::RichText::new("输入密码").size(15.0).strong().color(C_FG));
                    ui.add_space(8.0);
                    ui.label(egui::RichText::new(&d.prompt).size(12.5).color(C_MUTED));
                    ui.add_space(6.0);
                    let e = ui.add(
                        egui::TextEdit::singleline(&mut d.input)
                            .password(true)
                            .hint_text("密码")
                            .desired_width(f32::INFINITY),
                    );
                    if e.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        submit = true;
                    }
                    if let Some(err) = &d.err {
                        ui.add_space(4.0);
                        ui.label(egui::RichText::new(err).size(12.0).color(Color32::from_rgb(0xb3, 0x2d, 0x2d)));
                    }
                    ui.add_space(14.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(primary_button("确定")).clicked() {
                            submit = true;
                        }
                        if ui.button("取消").clicked() {
                            done = true;
                        }
                    });
                });
                if done {
                    if self.archive.is_none() {
                        self.status = "就绪 · 拖入文件或文件夹开始压缩，或用「文件 → 打开压缩包」".to_string();
                    }
                } else if submit {
                    let pw = d.input.clone();
                    if pw.is_empty() {
                        d.err = Some("请输入密码".into());
                        self.modal = Modal::Password(d);
                    } else {
                        match &d.action {
                            Pending::List(path) => {
                                self.archive_pw = Some(pw.clone());
                                self.begin_open(ctx, path.clone(), Some(pw));
                            }
                            Pending::Extract { archive, dest } => {
                                self.spawn_extract(ctx, archive.clone(), dest.clone(), Some(pw));
                            }
                            Pending::Test(path) => {
                                self.spawn_test(ctx, path.clone(), Some(pw));
                            }
                        }
                    }
                } else {
                    self.modal = Modal::Password(d);
                }
            }
            Modal::Compress(mut d) => {
                let mut cancel = false;
                let mut go = false;
                egui::Modal::new(egui::Id::new("compress_modal")).show(ctx, |ui| {
                    ui.set_width(440.0);
                    ui.label(egui::RichText::new("新建压缩包").size(15.0).strong().color(C_FG));
                    ui.add_space(6.0);
                    let names: Vec<String> = d
                        .inputs
                        .iter()
                        .take(3)
                        .map(|p| file_name_of(p))
                        .collect();
                    let more = if d.inputs.len() > 3 {
                        format!(" 等 {} 项", d.inputs.len())
                    } else {
                        String::new()
                    };
                    ui.label(
                        egui::RichText::new(format!(
                            "将压缩：{}{}  （共 {} 个文件 · {}）",
                            names.join("、"),
                            more,
                            d.total_items,
                            human(d.total_bytes)
                        ))
                        .size(12.5)
                        .color(C_MUTED),
                    );
                    ui.add_space(10.0);
                    egui::Grid::new("cgrid")
                        .num_columns(2)
                        .spacing([10.0, 9.0])
                        .show(ui, |ui| {
                            ui.label(egui::RichText::new("压缩格式").size(12.5).color(C_MUTED));
                            let prev_fmt = d.fmt_idx;
                            let r = egui::ComboBox::from_id_salt("fmt")
                                .width(260.0)
                                .selected_text([".fuck 原生（体积最小）", "zip（通用兼容）", "tar.gz"][d.fmt_idx])
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(&mut d.fmt_idx, 0, ".fuck 原生（体积最小）");
                                    ui.selectable_value(&mut d.fmt_idx, 1, "zip（通用兼容）");
                                    ui.selectable_value(&mut d.fmt_idx, 2, "tar.gz");
                                });
                            if r.response.changed() && prev_fmt != d.fmt_idx {
                                on_fmt_changed(&mut d, prev_fmt);
                            }
                            ui.end_row();

                            ui.label(egui::RichText::new("压缩方式").size(12.5).color(C_MUTED));
                            egui::ComboBox::from_id_salt("strat")
                                .width(260.0)
                                .selected_text(
                                    ["均衡 · 速度快（推荐）", "极限 · 体积最小（FCM）", "快一点（LZC）", "不压缩（仅打包）"]
                                        [d.strat_idx.min(3)],
                                )
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(&mut d.strat_idx, 0, "均衡 · 速度快（推荐）");
                                    ui.selectable_value(&mut d.strat_idx, 1, "极限 · 体积最小（FCM）");
                                    ui.selectable_value(&mut d.strat_idx, 2, "快一点（LZC）");
                                    ui.selectable_value(&mut d.strat_idx, 3, "不压缩（仅打包）");
                                });
                            ui.end_row();

                            ui.label(egui::RichText::new("输出到").size(12.5).color(C_MUTED));
                            ui.horizontal(|ui| {
                                if ui
                                    .add(egui::TextEdit::singleline(&mut d.out_path).desired_width(188.0))
                                    .changed()
                                {
                                    d.confirm_overwrite = false;
                                }
                                if ui.button("浏览…").clicked() {
                                    let name = Path::new(&d.out_path)
                                        .file_name()
                                        .map(|s| s.to_string_lossy().to_string())
                                        .unwrap_or_else(|| "archive.fuck".into());
                                    let ext = match d.fmt_idx {
                                        0 => ".fuck",
                                        1 => ".zip",
                                        _ => ".tgz",
                                    };
                                    if let Some(p) = rfd::FileDialog::new()
                                        .set_title("保存为")
                                        .set_file_name(&name)
                                        .add_filter(ext.trim_start_matches('.'), &[ext.trim_start_matches('.')])
                                        .save_file()
                                    {
                                        let mut p = p;
                                        if p.extension().is_none() {
                                            p.set_extension(ext.trim_start_matches('.'));
                                        }
                                        d.out_path = p.to_string_lossy().to_string();
                                        d.confirm_overwrite = false;
                                    }
                                }
                            });
                            ui.end_row();

                            ui.label(egui::RichText::new("加密").size(12.5).color(C_MUTED));
                            ui.add_enabled(
                                d.fmt_idx == 0,
                                egui::Checkbox::new(&mut d.use_pw, "设置密码（仅 .fuck 支持）"),
                            );
                            ui.end_row();
                        });
                    if d.use_pw && d.fmt_idx == 0 {
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new("密码").size(12.5).color(C_MUTED));
                            ui.add(egui::TextEdit::singleline(&mut d.pw).password(true).desired_width(150.0));
                            ui.label(egui::RichText::new("确认").size(12.5).color(C_MUTED));
                            ui.add(egui::TextEdit::singleline(&mut d.pw2).password(true).desired_width(150.0));
                        });
                    }
                    if let Some(err) = &d.err {
                        ui.add_space(4.0);
                        ui.label(egui::RichText::new(err).size(12.0).color(Color32::from_rgb(0xb3, 0x2d, 0x2d)));
                    }
                    ui.add_space(14.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if self.busy() {
                            ui.label(egui::RichText::new("有任务正在进行中，请稍候…").size(12.0).color(Color32::from_rgb(0x9a, 0x6a, 0x1c)));
                        } else if ui.add(primary_button("开始压缩")).clicked() {
                            go = true;
                        }
                        if ui.button("取消").clicked() {
                            cancel = true;
                        }
                    });
                });
                if cancel {
                    // drop dialog
                } else if go {
                    match prepare_compress(&mut d) {
                        Ok(()) => self.start_compress(ctx, d),
                        Err(e) => {
                            d.err = Some(e);
                            self.modal = Modal::Compress(d);
                        }
                    }
                } else {
                    self.modal = Modal::Compress(d);
                }
            }
        }
    }
}

// ---------------- helpers ----------------

#[derive(Clone, Copy)]
enum LaunchKind {
    Default,
    OpenAs,
}

fn sanitize_component(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            ':' | '*' | '?' | '"' | '<' | '>' | '|' | '/' | '\\' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect()
}

fn entry_temp_path(a: &ArchiveView, entry_name: &str) -> PathBuf {
    let mut p = std::env::temp_dir()
        .join("fuck-open")
        .join(sanitize_component(&a.file_name()));
    for comp in entry_name.replace('\\', "/").split('/') {
        if comp.is_empty() || comp == "." || comp == ".." {
            continue;
        }
        p.push(sanitize_component(comp));
    }
    p
}

#[cfg(windows)]
fn shell_open_default(path: &Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "shell32")]
    extern "system" {
        fn ShellExecuteW(
            hwnd: *mut core::ffi::c_void,
            op: *const u16,
            file: *const u16,
            params: *const u16,
            dir: *const u16,
            show: i32,
        ) -> *mut core::ffi::c_void;
    }
    let wide = |s: &std::ffi::OsStr| -> Vec<u16> { s.encode_wide().chain(std::iter::once(0)).collect() };
    let op = wide(std::ffi::OsStr::new("open"));
    let file = wide(path.as_os_str());
    let r = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            op.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            1,
        )
    } as isize;
    if r > 32 {
        Ok(())
    } else {
        Err(format!("ShellExecuteW 失败（错误码 {}），文件已提取到 {}", r, path.display()))
    }
}

#[cfg(not(windows))]
fn shell_open_default(path: &Path) -> Result<(), String> {
    // xdg-open is the freedesktop equivalent of ShellExecute("open").
    std::process::Command::new("xdg-open")
        .arg(path)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("无法启动 xdg-open（需要 xdg-utils）：{}；文件已提取到 {}", e, path.display()))
}

#[cfg(windows)]
fn shell_open_as(path: &Path) -> Result<(), String> {
    std::process::Command::new("rundll32.exe")
        .arg("shell32.dll,OpenAs_RunDLL")
        .arg(path)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("无法启动「打开方式」对话框：{}；文件已提取到 {}", e, path.display()))
}

/// On Linux there is no built-in "Open with…" dialog; hand the file to the desktop's default
/// handler (xdg-open).
#[cfg(not(windows))]
fn shell_open_as(path: &Path) -> Result<(), String> {
    shell_open_default(path)
}

/// Reveal a folder in the system file manager (Explorer / xdg-open).
fn open_dir_in_file_manager(dir: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        std::process::Command::new("explorer")
            .arg(dir)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("无法启动资源管理器：{}", e))
    }
    #[cfg(not(windows))]
    {
        std::process::Command::new("xdg-open")
            .arg(dir)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("无法启动 xdg-open（需要 xdg-utils）：{}", e))
    }
}

fn path_stats(inputs: &[PathBuf]) -> (u64, usize) {
    fn walk(p: &Path, bytes: &mut u64, files: &mut usize) {
        let Ok(md) = std::fs::symlink_metadata(p) else { return };
        if md.is_dir() {
            if let Ok(rd) = std::fs::read_dir(p) {
                for e in rd.flatten() {
                    walk(&e.path(), bytes, files);
                }
            }
        } else if md.is_file() {
            *bytes = bytes.saturating_add(md.len());
            *files += 1;
        }
    }
    let mut b = 0u64;
    let mut f = 0usize;
    for p in inputs {
        walk(p, &mut b, &mut f);
    }
    (b, f)
}

fn normalize_path(p: &Path) -> String {
    let abs = match std::fs::canonicalize(p) {
        Ok(c) => c,
        Err(_) => {
            if p.is_absolute() {
                p.to_path_buf()
            } else {
                std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")).join(p)
            }
        }
    };
    let s = abs.to_string_lossy().to_string();
    #[cfg(windows)]
    {
        // Windows paths are case-insensitive; compare normalized '\\' + lowercase.
        s.replace('/', "\\").to_lowercase()
    }
    #[cfg(not(windows))]
    {
        // POSIX paths are case-sensitive: use the canonical absolute path as-is.
        s
    }
}

/// Map common core error texts to friendly Chinese messages.
fn friendly_error(e: &str) -> String {
    let l = e.to_lowercase();
    if l.contains("wrong password") {
        return "密码错误，或文件已损坏".into();
    }
    if l.contains("password required") {
        return "这个压缩包已加密，需要输入密码".into();
    }
    if l.contains("archive is not encrypted") {
        return "这个压缩包没有设置密码".into();
    }
    if l.contains("payload integrity")
        || l.contains("header checksum")
        || l.contains("crc mismatch")
        || l.contains("sha256 mismatch")
        || l.contains("integrity check failed")
        || l.contains("segment")
        || l.contains("index truncated")
    {
        return "压缩包已损坏（数据校验失败）".into();
    }
    if l.contains("file length does not match")
        || l.contains("file too small")
        || l.contains("unexpected end")
        || l.contains("truncated")
        || l.contains("out of range")
    {
        return "压缩包不完整或已损坏".into();
    }
    if l.contains("unrecognized archive format") || l.contains("bad magic") {
        return "无法识别的文件格式（不是受支持的压缩包）".into();
    }
    if l.contains("decompression budget") {
        return "压缩包内容异常（解压大小超出安全限制）".into();
    }
    if l.contains("旧格式存档不兼容") {
        return "这是旧版本格式的存档，不兼容；请重新压缩该文件".into();
    }
    e.to_string()
}

fn detail_msg(friendly: &str, raw: &str) -> String {
    if friendly == raw {
        friendly.to_string()
    } else {
        format!("{}\n\n技术信息：{}", friendly, raw)
    }
}

/// Validate the compress dialog; handles the overwrite-confirm two-step.
fn prepare_compress(d: &mut CompressDialog) -> Result<(), String> {
    d.err = None;
    let out_s = d.out_path.trim().to_string();
    if out_s.is_empty() {
        return Err("请填写输出路径".into());
    }
    let out = PathBuf::from(&out_s);
    let out_norm = normalize_path(&out);
    for inp in &d.inputs {
        if normalize_path(inp) == out_norm {
            return Err("输出路径不能和输入相同，否则会覆盖源文件".into());
        }
    }
    if d.use_pw && d.fmt_idx == 0 {
        if d.pw.is_empty() {
            return Err("密码不能为空".into());
        }
        if d.pw != d.pw2 {
            return Err("两次输入的密码不一致".into());
        }
    }
    if out.exists() && !d.confirm_overwrite {
        d.confirm_overwrite = true;
        return Err("目标文件已存在，再点一次「开始压缩」将覆盖它".into());
    }
    Ok(())
}

fn on_fmt_changed(d: &mut CompressDialog, prev: usize) {
    const EXTS: [&str; 3] = [".fuck", ".zip", ".tgz"];
    let old_ext = EXTS[prev.min(2)];
    let new_ext = EXTS[d.fmt_idx.min(2)];
    let p = Path::new(d.out_path.trim());
    if let Some(name) = p.file_name().map(|n| n.to_string_lossy().to_string()) {
        let lower = name.to_lowercase();
        let stem: Option<&str> = if lower.ends_with(".tar.gz") {
            Some(&name[..name.len() - 7])
        } else if lower.ends_with(old_ext) {
            Some(&name[..name.len() - old_ext.len()])
        } else {
            None
        };
        if let Some(stem) = stem {
            let np = p.with_file_name(format!("{}{}", stem, new_ext));
            d.out_path = np.to_string_lossy().to_string();
        }
    }
    if d.fmt_idx != 0 {
        d.use_pw = false;
    }
    d.confirm_overwrite = false;
    d.err = None;
}

fn auto_log(dir: &Path, line: &str) {
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("log.txt")) {
        let _ = writeln!(f, "{}", line);
    }
}

fn save_png(path: &Path, img: &egui::ColorImage) -> Result<(), String> {
    let (w, h) = (img.size[0], img.size[1]);
    let mut buf = Vec::with_capacity(w * h * 4);
    for p in &img.pixels {
        buf.extend_from_slice(&[p.r(), p.g(), p.b(), p.a()]);
    }
    image::save_buffer(path, &buf, w as u32, h as u32, image::ExtendedColorType::Rgba8)
        .map_err(|e| format!("save png failed: {}", e))
}

fn install_fonts(ctx: &egui::Context) {
    let candidates = [
        // Windows
        "C:/Windows/Fonts/Deng.ttf",
        "C:/Windows/Fonts/Dengb.ttf",
        "C:/Windows/Fonts/msyh.ttc",
        "C:/Windows/Fonts/simhei.ttf",
        "C:/Windows/Fonts/simsun.ttc",
        "C:/Windows/Fonts/NotoSansSC-VF.ttf",
        // Linux (Debian/Ubuntu, Fedora, Arch, WSL)
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/google-noto-cjk/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
        "/usr/share/fonts/wenquanyi/wqy-microhei/wqy-microhei.ttc",
        "/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc",
        "/usr/share/fonts/truetype/droid/DroidSansFallbackFull.ttf",
        "/usr/share/fonts/truetype/arphic/uming.ttc",
    ];
    for p in candidates {
        if let Ok(bytes) = std::fs::read(p) {
            let mut fonts = egui::FontDefinitions::default();
            let mut fd = egui::FontData::from_owned(bytes);
            if p.ends_with(".ttc") {
                fd.index = 0;
            }
            fonts.font_data.insert("cjk".to_owned(), Arc::new(fd));
            for fam in [FontFamily::Proportional, FontFamily::Monospace] {
                fonts
                    .families
                    .entry(fam)
                    .or_default()
                    .insert(0, "cjk".to_owned());
            }
            ctx.set_fonts(fonts);
            return;
        }
    }
}

fn primary_button(text: &str) -> egui::Button<'static> {
    egui::Button::new(egui::RichText::new(text.to_string()).color(Color32::WHITE).strong())
        .fill(C_BLUE)
        .corner_radius(CornerRadius::same(5))
        .min_size(Vec2::new(84.0, 30.0))
}

fn file_name_of(p: &Path) -> String {
    p.file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| p.to_string_lossy().to_string())
}

fn human(n: u64) -> String {
    if n < 1024 {
        format!("{} B", n)
    } else if n < 1024 * 1024 {
        format!("{:.1} KB", n as f64 / 1024.0)
    } else if n < 1024 * 1024 * 1024 {
        format!("{:.2} MB", n as f64 / (1024.0 * 1024.0))
    } else {
        format!("{:.2} GB", n as f64 / (1024.0 * 1024.0 * 1024.0))
    }
}

fn looks_like_archive(p: &Path) -> bool {
    if let Ok(mut f) = std::fs::File::open(p) {
        use std::io::Read;
        let mut head = [0u8; 512];
        let n = f.read(&mut head).unwrap_or(0);
        return fuck_core::detect_format(&head[..n]).is_ok();
    }
    false
}

fn build_view(path: &Path, pw: Option<&str>) -> Result<ArchiveView, String> {
    let (fmt, items) = fuck_core::list(path, pw)?;
    let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    let mut total_raw = 0u64;
    let mut rows = Vec::with_capacity(items.len());
    let mut files = 0usize;
    let mut dirs = 0usize;
    for it in items {
        if it.is_dir {
            dirs += 1;
        } else {
            files += 1;
            total_raw += it.size;
        }
        rows.push(Row {
            name: it.path,
            size: it.size,
            mtime: it.mtime,
            comp: it.comp_size,
            is_dir: it.is_dir,
        });
    }
    let mut encrypted = false;
    let mut version = None;
    let mut codec = String::new();
    if fmt == Format::Fuck {
        if let Ok(info) = fuck_core::format::fuck_info(path) {
            encrypted = info.encrypted;
            version = Some(info.version);
            codec = fuck_core::format::codec_name(info.payload_codec).to_string();
        }
    }
    Ok(ArchiveView {
        path: path.to_path_buf(),
        format: fmt,
        size,
        total_raw,
        files,
        dirs,
        rows,
        encrypted,
        version,
        codec,
    })
}

fn view_status(v: &ArchiveView) -> String {
    if v.total_raw == 0 {
        return format!("已打开 · {} 个文件 · 空归档", v.files);
    }
    format!(
        "已打开 · {} 个文件 · {} → {} · 省 {:.1}%{}",
        v.files,
        human(v.total_raw),
        human(v.size),
        v.saved_pct(),
        if v.encrypted { " · 已加密" } else { "" }
    )
}

fn build_report(a: &ArchiveView) -> String {
    let mut s = String::new();
    s.push_str(&format!("压缩包：{}\n", a.path.display()));
    s.push_str(&format!(
        "格式：{}{} · 加密：{}\n",
        a.format.label(),
        a.version.map(|v| format!(" v{}", v)).unwrap_or_default(),
        if a.encrypted { "是" } else { "否" }
    ));
    if a.format == Format::Fuck && !a.codec.is_empty() {
        s.push_str(&format!("载荷编码：{}\n", a.codec));
    }
    s.push_str(&format!("文件：{} 个 · 文件夹：{} 个\n", a.files, a.dirs));
    s.push_str(&format!("原始大小：{}（{} B）\n", human(a.total_raw), a.total_raw));
    s.push_str(&format!("压缩后大小：{}（{} B）\n", human(a.size), a.size));
    if a.total_raw > 0 {
        s.push_str(&format!("体积减少：{:.1}%\n", a.saved_pct()));
    }
    s
}

fn is_text_ext(ext: &str) -> bool {
    matches!(
        ext,
        "txt" | "md" | "rs" | "py" | "json" | "xml" | "html" | "htm" | "css" | "js" | "ts" | "c" | "h"
            | "cpp" | "hpp" | "go" | "java" | "log" | "csv" | "yml" | "yaml" | "toml" | "ini" | "doc"
            | "docx" | "pdf" | "xls" | "xlsx" | "ppt" | "pptx" | "rtf"
    )
}
fn is_exe_ext(ext: &str) -> bool {
    matches!(ext, "exe" | "dll" | "sys" | "ocx" | "so" | "msi" | "bat" | "cmd" | "ps1" | "com")
}
fn is_zip_ext(ext: &str) -> bool {
    matches!(
        ext,
        "zip" | "fuck" | "gz" | "tgz" | "tar" | "7z" | "rar" | "bz2" | "xz" | "zst" | "z" | "cab" | "iso"
    )
}

fn row_kind(r: &Row) -> (&'static str, Color32) {
    if r.is_dir {
        return ("D", ICON_FOLDER);
    }
    let name = r.name.trim_end_matches('/');
    let ext = Path::new(name)
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let base = name.rsplit('/').next().unwrap_or(name).to_lowercase();
    if base == "hosts" || base == "services" || base.starts_with(' ') {
        return ("T", ICON_TEXT);
    }
    if is_exe_ext(&ext) {
        ("EX", ICON_EXE)
    } else if is_text_ext(&ext) {
        ("T", ICON_TEXT)
    } else if is_zip_ext(&ext) {
        ("Z", ICON_ZIP)
    } else {
        ("?", Color32::from_rgb(0x8a, 0x99, 0xa6))
    }
}

// ---------------- toolbar ----------------

#[derive(Clone, Copy)]
enum TIcon {
    Cube,
    Tray,
    Search,
    Trash,
    Report,
    Check,
    Eye,
    Up,
}

fn toolbar_btn(ui: &mut egui::Ui, icon: TIcon, label: &str, primary: bool, enabled: bool) -> bool {
    let galley = ui.fonts(|f| f.layout_no_wrap(label.to_string(), font(12.5), C_FG));
    let w = galley.size().x + 22.0 + 15.0 + 10.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 28.0), if enabled { Sense::click() } else { Sense::hover() });
    let hovered = enabled && resp.hovered();
    let p = ui.painter();
    let (bg, fg, ic) = if primary {
        let bg = if hovered { C_BLUE_DARK } else { C_BLUE };
        (Some(bg), Color32::WHITE, Color32::WHITE)
    } else if hovered {
        (Some(Color32::from_rgb(0xe7, 0xee, 0xf8)), C_FG, C_FG)
    } else {
        (None, if enabled { C_FG } else { Color32::from_rgb(0xa8, 0xb4, 0xbe) }, if enabled { Color32::from_rgb(0x3b, 0x4b, 0x58) } else { Color32::from_rgb(0xa8, 0xb4, 0xbe) })
    };
    if let Some(bg) = bg {
        p.rect_filled(rect, CornerRadius::same(5), bg);
    }
    let ic_center = Pos2::new(rect.left() + 16.0, rect.center().y);
    paint_ticon(p, ic_center, icon, ic);
    p.text(
        Pos2::new(rect.left() + 30.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        font(12.5),
        fg,
    );
    if enabled && resp.clicked() {
        ui.ctx().request_repaint();
        return true;
    }
    false
}

fn toolbar_sep(ui: &mut egui::Ui) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(13.0, 22.0), Sense::hover());
    ui.painter().line_segment(
        [Pos2::new(r.center().x, r.top() + 2.0), Pos2::new(r.center().x, r.bottom() - 2.0)],
        Stroke::new(1.0_f32, Color32::from_rgb(0xd9, 0xe0, 0xe7)),
    );
}

fn paint_ticon(p: &egui::Painter, c: Pos2, ic: TIcon, col: Color32) {
    let s = Stroke::new(1.7_f32, col);
    let o = |dx: f32, dy: f32| Pos2::new(c.x + dx, c.y + dy);
    match ic {
        TIcon::Cube => {
            p.add(egui::Shape::closed_line(
                vec![o(0.0, -7.0), o(6.2, -3.4), o(6.2, 3.6), o(0.0, 7.0), o(-6.2, 3.6), o(-6.2, -3.4)],
                s,
            ));
            p.line_segment([o(-6.2, -3.4), o(0.0, 0.2)], s);
            p.line_segment([o(6.2, -3.4), o(0.0, 0.2)], s);
            p.line_segment([o(0.0, 0.2), o(0.0, 7.0)], s);
        }
        TIcon::Tray => {
            p.add(egui::Shape::line(vec![o(-6.0, 2.0), o(-6.0, 6.0), o(6.0, 6.0), o(6.0, 2.0)], s));
            p.line_segment([o(0.0, -6.0), o(0.0, 3.0)], s);
            p.add(egui::Shape::line(vec![o(-3.4, 0.0), o(0.0, 3.2), o(3.4, 0.0)], s));
        }
        TIcon::Search => {
            p.circle_stroke(o(-1.0, -1.0), 4.8, s);
            p.line_segment([o(2.6, 2.6), o(6.0, 6.0)], s);
        }
        TIcon::Trash => {
            p.line_segment([o(-6.0, -4.6), o(6.0, -4.6)], s);
            p.add(egui::Shape::line(vec![o(-2.2, -4.6), o(-2.2, -6.6), o(2.2, -6.6), o(2.2, -4.6)], s));
            p.add(egui::Shape::line(vec![o(-4.6, -4.6), o(-3.8, 6.2), o(3.8, 6.2), o(4.6, -4.6)], s));
            p.line_segment([o(-1.5, -1.2), o(-1.5, 3.4)], s);
            p.line_segment([o(1.5, -1.2), o(1.5, 3.4)], s);
        }
        TIcon::Report => {
            p.rect_stroke(Rect::from_center_size(o(0.0, 0.0), Vec2::new(11.0, 13.0)), CornerRadius::same(1), s, StrokeKind::Middle);
            p.line_segment([o(-3.2, -2.6), o(3.2, -2.6)], s);
            p.line_segment([o(-3.2, 0.0), o(3.2, 0.0)], s);
            p.line_segment([o(-3.2, 2.6), o(1.4, 2.6)], s);
        }
        TIcon::Check => {
            p.add(egui::Shape::line(vec![o(-5.4, 0.2), o(-1.6, 4.0), o(5.6, -4.0)], s));
        }
        TIcon::Up => {
            p.line_segment([o(0.0, -5.5), o(0.0, 6.0)], s);
            p.add(egui::Shape::line(vec![o(-4.2, -1.6), o(0.0, -5.8), o(4.2, -1.6)], s));
            p.line_segment([o(-5.5, 6.2), o(5.5, 6.2)], s);
        }
        TIcon::Eye => {
            p.rect_stroke(
                Rect::from_center_size(c, Vec2::new(14.0, 9.0)),
                CornerRadius::same(4),
                s,
                StrokeKind::Middle,
            );
            p.circle_stroke(c, 2.0, s);
        }
    }
}

// ---------------- central views ----------------

fn draw_empty_state(ui: &mut egui::Ui, act: &mut Option<MenuAct>) {
    let full = ui.available_rect_before_wrap();
    let mut add = false;
    let mut open = false;
    let box_w = 580.0_f32.min((full.width() - 40.0).max(300.0));
    let box_h = 340.0_f32.min((full.height() - 36.0).max(250.0));
    ui.vertical_centered(|ui| {
        ui.add_space(((full.height() - box_h) / 2.0 - 6.0).max(8.0));
        let (rect, _) = ui.allocate_exact_size(Vec2::new(box_w, box_h), Sense::hover());
        // dashed drop zone background
        {
            let p = ui.painter().clone();
            let rr = rect.shrink(1.0);
            p.rect_filled(rr, CornerRadius::same(14), Color32::from_rgb(0xfa, 0xfc, 0xfe));
            let stroke = Stroke::new(1.5_f32, Color32::from_rgb(0xb9, 0xc9, 0xd4));
            let dash = 7.0_f32;
            let mut x = rr.left() + 10.0;
            while x < rr.right() - 10.0 {
                let xe = (x + dash).min(rr.right() - 10.0);
                p.line_segment([Pos2::new(x, rr.top()), Pos2::new(xe, rr.top())], stroke);
                p.line_segment([Pos2::new(x, rr.bottom()), Pos2::new(xe, rr.bottom())], stroke);
                x += dash * 2.0;
            }
            let mut y = rr.top() + 10.0;
            while y < rr.bottom() - 10.0 {
                let ye = (y + dash).min(rr.bottom() - 10.0);
                p.line_segment([Pos2::new(rr.left(), y), Pos2::new(rr.left(), ye)], stroke);
                p.line_segment([Pos2::new(rr.right(), y), Pos2::new(rr.right(), ye)], stroke);
                y += dash * 2.0;
            }
        }
        // content inside the box
        let inner = rect.shrink2(Vec2::new(24.0, 20.0));
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(inner)
                .layout(egui::Layout::top_down(egui::Align::Center)),
        );
        child.add_space(34.0);
        let (ir, _) = child.allocate_exact_size(Vec2::new(64.0, 64.0), Sense::hover());
        {
            let c = ir.center();
            let p = child.painter();
            let s = Stroke::new(2.0_f32, Color32::from_rgb(0x9f, 0xb3, 0xc2));
            let o = |dx: f32, dy: f32| Pos2::new(c.x + dx, c.y + dy);
            p.add(egui::Shape::closed_line(
                vec![o(0.0, -24.0), o(22.0, -12.0), o(22.0, 12.0), o(0.0, 24.0), o(-22.0, 12.0), o(-22.0, -12.0)],
                s,
            ));
            p.line_segment([o(-22.0, -12.0), o(0.0, 1.0)], s);
            p.line_segment([o(22.0, -12.0), o(0.0, 1.0)], s);
            p.line_segment([o(0.0, 1.0), o(0.0, 24.0)], s);
        }
        child.add_space(12.0);
        child.label(egui::RichText::new("拖入文件或文件夹，开始压缩").size(16.0).strong().color(C_FG));
        child.add_space(4.0);
        child.label(
            egui::RichText::new("默认生成 .fuck（体积最小），也可以选 zip / tar.gz；打开已有压缩包还能直接预览")
                .size(12.5)
                .color(C_MUTED),
        );
        child.add_space(16.0);
        child.horizontal(|ui| {
            let total_w = 196.0 + 16.0;
            ui.add_space((ui.available_width() - total_w).max(0.0) / 2.0);
            if ui.add(primary_button("添加压缩…")).clicked() {
                add = true;
            }
            if ui.add(egui::Button::new("打开压缩包…").min_size(Vec2::new(96.0, 30.0))).clicked() {
                open = true;
            }
        });
        child.add_space(14.0);
        child.label(egui::RichText::new("v0.4.0 · 支持 .fuck / .zip / .tar / .tar.gz").size(11.5).color(C_DIM));
    });
    if add {
        *act = Some(MenuAct::AddCompress);
    }
    if open {
        *act = Some(MenuAct::OpenArchive);
    }
}

fn fit_text(ui: &egui::Ui, text: &str, max_w: f32) -> String {
    if max_w <= 8.0 {
        return String::new();
    }
    let w = |t: &str| ui.fonts(|f| f.layout_no_wrap(t.to_string(), font(12.5), C_FG)).size().x;
    if w(text) <= max_w {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut lo = 0usize;
    let mut hi = chars.len();
    while lo < hi {
        let mid = (lo + hi + 1) / 2;
        let mut s: String = chars[..mid].iter().collect();
        s.push('…');
        if w(&s) <= max_w {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    let mut s: String = chars[..lo].iter().collect();
    s.push('…');
    s
}

fn fmt_mtime(unix: u64) -> String {
    if unix == 0 {
        return "—".into();
    }
    let secs = unix as i64 + 8 * 3600; // display in UTC+8
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    let z = days + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let dd = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{:04}-{:02}-{:02} {:02}:{:02}", y, m, dd, rem / 3600, (rem % 3600) / 60)
}

#[derive(Clone)]
struct ViewRow {
    idx: Option<usize>,
    name: String,
    is_dir: bool,
    is_up: bool,
    size: u64,
    mtime: u64,
    comp: Option<u64>,
}

fn split_path(p: &str, _is_dir: bool) -> Vec<&str> {
    p.trim_end_matches('/')
        .split('/')
        .filter(|c| !c.is_empty() && *c != ".")
        .collect()
}

/// Direct children of `cwd` (folders first, then files, alphabetical) + a ".." entry when not at root.
/// Folders that only exist implicitly via file paths (e.g. zip without dir entries) are synthesized.
fn build_view_rows(a: &ArchiveView, cwd: &[String]) -> Vec<ViewRow> {
    let depth = cwd.len();
    let mut dirs: std::collections::BTreeMap<String, ViewRow> = std::collections::BTreeMap::new();
    let mut files: Vec<ViewRow> = Vec::new();
    for (i, r) in a.rows.iter().enumerate() {
        let comps = split_path(&r.name, r.is_dir);
        if comps.len() <= depth || comps[..depth].iter().zip(cwd.iter()).any(|(x, y)| x != y) {
            continue;
        }
        if comps.len() == depth + 1 {
            if r.is_dir {
                dirs.insert(
                    comps[depth].to_string(),
                    ViewRow {
                        idx: Some(i),
                        name: comps[depth].to_string(),
                        is_dir: true,
                        is_up: false,
                        size: 0,
                        mtime: r.mtime,
                        comp: None,
                    },
                );
            } else {
                files.push(ViewRow {
                    idx: Some(i),
                    name: comps[depth].to_string(),
                    is_dir: false,
                    is_up: false,
                    size: r.size,
                    mtime: r.mtime,
                    comp: r.comp,
                });
            }
        } else {
            dirs.entry(comps[depth].to_string()).or_insert_with(|| ViewRow {
                idx: None,
                name: comps[depth].to_string(),
                is_dir: true,
                is_up: false,
                size: 0,
                mtime: 0,
                comp: None,
            });
        }
    }
    // prefer explicit folder entries (they carry idx/mtime) if they appeared late
    for (i, r) in a.rows.iter().enumerate() {
        if !r.is_dir {
            continue;
        }
        let comps = split_path(&r.name, true);
        if comps.len() == depth + 1
            && comps[..depth].iter().zip(cwd.iter()).all(|(x, y)| x == y)
        {
            if let Some(d) = dirs.get_mut(comps[depth]) {
                d.idx = Some(i);
                d.mtime = r.mtime;
            }
        }
    }
    files.sort_by(|x, y| x.name.cmp(&y.name));
    let mut out = Vec::new();
    if depth > 0 {
        out.push(ViewRow {
            idx: None,
            name: "..（上一级）".to_string(),
            is_dir: true,
            is_up: true,
            size: 0,
            mtime: 0,
            comp: None,
        });
    }
    out.extend(dirs.into_values());
    out.extend(files);
    out
}

fn row_kind_view(r: &ViewRow) -> (&'static str, Color32) {
    if r.is_up {
        return ("↑", ICON_FOLDER);
    }
    if r.is_dir {
        return ("D", ICON_FOLDER);
    }
    let ext = Path::new(&r.name)
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let base = r.name.to_lowercase();
    if base == "hosts" || base == "services" {
        return ("T", ICON_TEXT);
    }
    if is_exe_ext(&ext) {
        ("EX", ICON_EXE)
    } else if is_text_ext(&ext) {
        ("T", ICON_TEXT)
    } else if is_zip_ext(&ext) {
        ("Z", ICON_ZIP)
    } else {
        ("?", Color32::from_rgb(0x8a, 0x99, 0xa6))
    }
}

fn draw_table(ui: &mut egui::Ui, _a: &ArchiveView, view: &[ViewRow], selected: &mut Option<usize>, open_request: &mut Option<usize>) {
    let w = ui.available_width();
    let narrow = w < 900.0;
    let c_icon = 26.0;
    let c_raw = 92.0;
    let c_comp = 92.0;
    let c_save = 80.0;
    let c_type = if narrow { 0.0 } else { 96.0 };
    let c_time = if narrow { 0.0 } else { 132.0 };
    let xl = 14.0;
    let inner_w = w - 2.0 * xl;
    let c_name = (inner_w - c_icon - c_raw - c_comp - c_save - c_type - c_time).max(140.0);
    let x_icon = xl;
    let x_name = xl + c_icon;
    let name_w = (c_name - 8.0).max(20.0);
    let x_raw_r = xl + c_icon + c_name + c_raw - 6.0;
    let x_comp_r = x_raw_r + c_comp;
    let x_save_r = x_comp_r + c_save;
    let x_type_l = x_save_r + 6.0;
    let x_time_l = x_type_l + c_type;
    let time_w = (c_time - 6.0).max(20.0);

    // header
    let (hrect, _) = ui.allocate_exact_size(Vec2::new(w, 30.0), Sense::hover());
    {
        let p = ui.painter();
        p.rect_filled(hrect, CornerRadius::ZERO, C_SOFT);
        p.line_segment(
            [Pos2::new(hrect.left(), hrect.bottom() - 0.5), Pos2::new(hrect.right(), hrect.bottom() - 0.5)],
            Stroke::new(1.0_f32, C_LINE),
        );
        let y = hrect.center().y;
        let l = hrect.left();
        let hc = Color32::from_rgb(0x6a, 0x7a, 0x88);
        p.text(Pos2::new(l + x_name, y), Align2::LEFT_CENTER, "名称", font(11.5), hc);
        p.text(Pos2::new(l + x_raw_r, y), Align2::RIGHT_CENTER, "原始大小", font(11.5), hc);
        p.text(Pos2::new(l + x_comp_r, y), Align2::RIGHT_CENTER, "压缩后", font(11.5), hc);
        p.text(Pos2::new(l + x_save_r, y), Align2::RIGHT_CENTER, "节省", font(11.5), hc);
        if !narrow {
            p.text(Pos2::new(l + x_type_l, y), Align2::LEFT_CENTER, "类型", font(11.5), hc);
            p.text(Pos2::new(l + x_time_l, y), Align2::LEFT_CENTER, "修改时间", font(11.5), hc);
        }
    }

    let mut new_sel: Option<usize> = None;
    egui::ScrollArea::vertical()
        .id_salt(("file_table", view.len()))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for (vi, r) in view.iter().enumerate() {
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 32.0), Sense::click());
                let is_sel = r.idx.is_some() && *selected == r.idx;
                let bg = if is_sel {
                    C_SEL
                } else if resp.hovered() {
                    C_HOVER
                } else {
                    C_PANEL
                };
                let p = ui.painter();
                p.rect_filled(rect, CornerRadius::ZERO, bg);
                p.line_segment(
                    [Pos2::new(rect.left(), rect.bottom() - 0.5), Pos2::new(rect.right(), rect.bottom() - 0.5)],
                    Stroke::new(1.0_f32, C_ROWLINE),
                );
                let y = rect.center().y;
                let l = rect.left();
                let (code, col) = row_kind_view(r);
                let ir = Rect::from_min_size(Pos2::new(l + x_icon, y - 9.0), Vec2::new(18.0, 18.0));
                p.rect_filled(ir, CornerRadius::same(4), col);
                p.text(ir.center(), Align2::CENTER_CENTER, code, font(if code.len() > 1 { 7.5 } else { 9.5 }), Color32::WHITE);
                let full_name = if r.is_dir && !r.is_up { format!("{}/", r.name) } else { r.name.clone() };
                let name_txt = fit_text(ui, &full_name, name_w);
                let p = ui.painter();
                p.text(Pos2::new(l + x_name, y), Align2::LEFT_CENTER, name_txt, font(12.5), C_FG);
                if r.is_dir {
                    p.text(Pos2::new(l + x_raw_r, y), Align2::RIGHT_CENTER, "—", font(12.0), C_DIM);
                    p.text(Pos2::new(l + x_comp_r, y), Align2::RIGHT_CENTER, "—", font(12.0), C_DIM);
                    p.text(Pos2::new(l + x_save_r, y), Align2::RIGHT_CENTER, "—", font(12.0), C_DIM);
                    if !narrow {
                        p.text(Pos2::new(l + x_type_l, y), Align2::LEFT_CENTER, if r.is_up { "返回上级" } else { "文件夹" }, font(12.0), C_DIM);
                        let mt = fmt_mtime(r.mtime);
                        p.text(Pos2::new(l + x_time_l, y), Align2::LEFT_CENTER, mt, font(12.0), C_DIM);
                    }
                } else {
                    p.text(Pos2::new(l + x_raw_r, y), Align2::RIGHT_CENTER, human(r.size), font(12.0), C_FG);
                    match r.comp {
                        Some(c) => {
                            p.text(Pos2::new(l + x_comp_r, y), Align2::RIGHT_CENTER, human(c), font(12.0), C_FG);
                            let raw = if r.size > 0 { (1.0 - c as f64 / r.size as f64) * 100.0 } else { 0.0 };
                            let shown = if raw.abs() < 0.05 { 0.0 } else { raw };
                            let scol = if shown <= 0.0 { C_DIM } else { C_GOOD };
                            p.text(
                                Pos2::new(l + x_save_r, y),
                                Align2::RIGHT_CENTER,
                                format!("{:.1}%", shown),
                                font(12.0),
                                scol,
                            );
                        }
                        None => {
                            p.text(Pos2::new(l + x_comp_r, y), Align2::RIGHT_CENTER, "—", font(12.0), C_DIM);
                            p.text(Pos2::new(l + x_save_r, y), Align2::RIGHT_CENTER, "—", font(12.0), C_DIM);
                        }
                    }
                    if !narrow {
                        let tname = type_name(&r.name);
                        p.text(Pos2::new(l + x_type_l, y), Align2::LEFT_CENTER, tname, font(12.0), C_DIM);
                        let mt = fmt_mtime(r.mtime);
                        let mt = fit_text(ui, &mt, time_w);
                        let p = ui.painter();
                        p.text(Pos2::new(l + x_time_l, y), Align2::LEFT_CENTER, mt, font(12.0), C_DIM);
                    }
                }
                if resp.double_clicked() {
                    *open_request = Some(vi);
                } else if resp.clicked() {
                    if let Some(idx) = r.idx {
                        new_sel = Some(idx);
                    }
                }
            }
            if view.is_empty() {
                ui.add_space(28.0);
                ui.vertical_centered(|ui| {
                    ui.label(egui::RichText::new("这个文件夹是空的").size(12.5).color(C_DIM));
                });
            }
            ui.add_space(6.0);
        });
    if let Some(i) = new_sel {
        *selected = Some(i);
    }
}

/// Bytes of a text/binary entry read for preview (text shows at most 256 KiB, hex 4 KiB).
const PREVIEW_PREFIX: usize = 256 * 1024;
/// FCM bytes to decode before a preview switches from the shared lazy reader to the parallel
/// full-entry decoder (single-threaded lazy decode runs ~0.3 MB/s).
const PARALLEL_PREVIEW_COST: u64 = 2 << 20;

fn img_ext(ext: &str) -> bool {
    matches!(ext, "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp")
}

/// Extensions that are (almost always) text and cheap to preview.
fn text_ext(ext: &str) -> bool {
    matches!(
        ext,
        "txt" | "md" | "markdown" | "json" | "xml" | "yaml" | "yml" | "toml" | "ini" | "cfg"
            | "conf" | "config" | "log" | "csv" | "tsv" | "html" | "htm" | "css" | "scss"
            | "less" | "js" | "mjs" | "cjs" | "ts" | "jsx" | "tsx" | "vue" | "rs" | "py"
            | "c" | "h" | "cc" | "cpp" | "hpp" | "cs" | "java" | "kt" | "go" | "rb" | "php"
            | "lua" | "pl" | "sh" | "bash" | "bat" | "cmd" | "ps1" | "sql" | "lock" | "deps"
            | "props" | "properties" | "env" | "gitignore" | "editorconfig" | "srt" | "ass"
            | "vtt" | "tex" | "rst" | "gradle" | "cmake" | "mk" | "diff" | "patch"
    )
}

fn looks_like_image(bytes: &[u8]) -> bool {
    bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        || bytes.starts_with(&[0xFF, 0xD8, 0xFF])
        || bytes.starts_with(b"GIF87a")
        || bytes.starts_with(b"GIF89a")
        || looks_like_bmp(bytes)
        || (bytes.len() > 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP")
}

/// "BM" alone matches ordinary text ("BMW ..."); also require the reserved field to be zero
/// and the DIB header size to be one of the known values.
fn looks_like_bmp(b: &[u8]) -> bool {
    if b.len() < 26 || &b[0..2] != b"BM" {
        return false;
    }
    if b[6..10] != [0, 0, 0, 0] {
        return false;
    }
    let dib = u32::from_le_bytes([b[14], b[15], b[16], b[17]]);
    matches!(dib, 12 | 40 | 52 | 56 | 108 | 124)
}

fn looks_like_text(bytes: &[u8]) -> bool {
    if bytes.is_empty() {
        return true;
    }
    let probe = &bytes[..bytes.len().min(8192)];
    if probe.starts_with(&[0xFF, 0xFE]) || probe.starts_with(&[0xFE, 0xFF]) || probe.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return true;
    }
    let mut ctrl = 0usize;
    for &b in probe {
        if b == 0 {
            return false;
        }
        if b < 0x09 || (b > 0x0D && b < 0x20) {
            ctrl += 1;
        }
    }
    if ctrl * 100 > probe.len() * 5 {
        return false;
    }
    if std::str::from_utf8(probe).is_ok() {
        return true;
    }
    let (_, _, had) = encoding_rs::GBK.decode(probe);
    !had
}

fn decode_text(bytes: &[u8], truncated: bool) -> (String, &'static str) {
    let slice = bytes;
    if slice.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return (String::from_utf8_lossy(&slice[3..]).to_string(), "UTF-8");
    }
    if slice.starts_with(&[0xFF, 0xFE]) {
        let (c, _, _) = encoding_rs::UTF_16LE.decode(&slice[2..]);
        return (c.to_string(), "UTF-16 LE");
    }
    if slice.starts_with(&[0xFE, 0xFF]) {
        let (c, _, _) = encoding_rs::UTF_16BE.decode(&slice[2..]);
        return (c.to_string(), "UTF-16 BE");
    }
    if let Ok(s) = std::str::from_utf8(slice) {
        return (s.to_string(), "UTF-8");
    }
    if truncated {
        // The cut may split the last multi-byte UTF-8 character: drop 1..=3 trailing bytes.
        for k in 1..=3usize {
            if slice.len() > k {
                if let Ok(s) = std::str::from_utf8(&slice[..slice.len() - k]) {
                    return (s.to_string(), "UTF-8");
                }
            }
        }
    }
    let (cow, _, had) = encoding_rs::GBK.decode(slice);
    if !had {
        return (cow.to_string(), "GBK");
    }
    if truncated {
        // A cut inside a double-byte GBK character leaves a dangling lead byte: drop 1..=2
        // trailing bytes and retry GBK before falling back to lossy UTF-8.
        for k in 1..=2usize {
            if slice.len() > k {
                let (cow, _, had) = encoding_rs::GBK.decode(&slice[..slice.len() - k]);
                if !had {
                    return (cow.to_string(), "GBK");
                }
            }
        }
    }
    (String::from_utf8_lossy(slice).to_string(), "未知")
}

fn make_preview(
    ctx: &egui::Context,
    name: &str,
    real_size: u64,
    complete: bool,
    bytes: Vec<u8>,
) -> PreviewState {
    let ext = Path::new(name)
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if img_ext(&ext) || looks_like_image(&bytes) {
        match image::load_from_memory(&bytes) {
            Ok(img) => {
                let rgba = img.to_rgba8();
                let (w, h) = (rgba.width() as usize, rgba.height() as usize);
                if w == 0 || h == 0 {
                    return PreviewState::Error("无法解码图片".into());
                }
                if w.saturating_mul(h) > 40_000_000 {
                    return PreviewState::Error(format!("图片分辨率过大（{}×{}），不加载预览", w, h));
                }
                let cimg = egui::ColorImage::from_rgba_unmultiplied([w, h], rgba.as_raw());
                let tex = ctx.load_texture("fuck-preview-img", cimg, egui::TextureOptions::LINEAR);
                return PreviewState::Image { tex: Some(tex), w, h };
            }
            Err(e) => return PreviewState::Error(format!("图片解码失败：{}", e)),
        }
    }
    let force_text = is_text_ext(&ext)
        || matches!(
            ext.as_str(),
            "bat" | "cmd" | "ps1" | "properties" | "cfg" | "conf" | "env" | "gitignore" | "lock"
        );
    if force_text || looks_like_text(&bytes) {
        const CAP: usize = 256 * 1024;
        let truncated = bytes.len() > CAP || (!complete && real_size > bytes.len() as u64);
        let slice = &bytes[..bytes.len().min(CAP)];
        let (text, enc) = decode_text(slice, truncated);
        return PreviewState::Text { text, enc, truncated };
    }
    const HCAP: usize = 4096;
    let shown = bytes.len().min(HCAP);
    let mut out = String::with_capacity(shown * 4);
    let mut off = 0usize;
    while off < shown {
        let end = (off + 16).min(shown);
        out.push_str(&format!("{:08x}  ", off));
        for i in 0..16 {
            if off + i < end {
                out.push_str(&format!("{:02x} ", bytes[off + i]));
            } else {
                out.push_str("   ");
            }
            if i == 7 {
                out.push(' ');
            }
        }
        out.push_str(" |");
        for i in off..end {
            let b = bytes[i];
            out.push(if (0x20..0x7f).contains(&b) { b as char } else { '.' });
        }
        out.push_str("|\n");
        off = end;
    }
    let total = if complete { bytes.len() } else { real_size as usize };
    PreviewState::Hex { text: out, shown, total }
}

fn pv_chip(ui: &mut egui::Ui, text: &str) {
    egui::Frame::new()
        .fill(C_SOFT)
        .stroke(Stroke::new(1.0_f32, C_LINE))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(egui::Margin::symmetric(6, 2))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(text).size(11.0).color(C_MUTED));
        });
}

#[derive(Default)]
struct PreviewAct {
    open_default: bool,
    open_as: bool,
    save_as: bool,
}

fn draw_preview(
    ui: &mut egui::Ui,
    a: &ArchiveView,
    sel: Option<usize>,
    state: &PreviewState,
    act: &mut PreviewAct,
    prog: (u64, u64),
) {
    let row = sel.and_then(|i| a.rows.get(i));
    let Some(r) = row else {
        ui.add_space(48.0);
        ui.vertical_centered(|ui| {
            ui.label(egui::RichText::new("预览").size(13.0).strong().color(C_MUTED));
            ui.add_space(4.0);
            ui.label(egui::RichText::new("在左侧点选一个文件，这里直接显示内容").size(12.0).color(C_DIM));
            ui.add_space(2.0);
            ui.label(egui::RichText::new("支持文本（UTF-8 / GBK / UTF-16）、图片、二进制十六进制").size(11.5).color(C_DIM));
        });
        return;
    };
    let (code, col) = row_kind(r);
    ui.horizontal_wrapped(|ui| {
        let (ir, _) = ui.allocate_exact_size(Vec2::new(18.0, 18.0), Sense::hover());
        ui.painter().rect_filled(ir, CornerRadius::same(4), col);
        ui.painter().text(
            ir.center(),
            Align2::CENTER_CENTER,
            code,
            font(if code.len() > 1 { 7.5 } else { 9.5 }),
            Color32::WHITE,
        );
        let short = r.name.rsplit('/').next().unwrap_or(&r.name);
        ui.add(egui::Label::new(egui::RichText::new(short).size(13.0).strong().color(C_FG)));
    });
    let info = if r.is_dir {
        format!("文件夹 · {}", r.name.trim_end_matches('/'))
    } else {
        format!("{} · {}", human(r.size), type_name(&r.name))
    };
    ui.add(egui::Label::new(egui::RichText::new(info).size(11.5).color(C_MUTED)));
    ui.add_space(6.0);
    let (dr, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(dr, CornerRadius::ZERO, C_LINE);
    if !r.is_dir {
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if ui
                .add(
                    egui::Button::new(egui::RichText::new("用默认程序打开").size(12.0).color(Color32::WHITE))
                        .fill(C_BLUE)
                        .corner_radius(CornerRadius::same(5))
                        .min_size(Vec2::new(0.0, 26.0)),
                )
                .on_hover_text("解压到临时目录并用 Windows 默认关联程序打开（也可以双击列表行）")
                .clicked()
            {
                act.open_default = true;
            }
            if ui
                .add(egui::Button::new(egui::RichText::new("打开方式…").size(12.0)).corner_radius(CornerRadius::same(5)).min_size(Vec2::new(0.0, 26.0)))
                .on_hover_text("选择用哪个程序打开")
                .clicked()
            {
                act.open_as = true;
            }
            if ui
                .add(egui::Button::new(egui::RichText::new("另存为…").size(12.0)).corner_radius(CornerRadius::same(5)).min_size(Vec2::new(0.0, 26.0)))
                .on_hover_text("把选中的文件提取到指定位置")
                .clicked()
            {
                act.save_as = true;
            }
        });
    }
    ui.add_space(8.0);
    match state {
        PreviewState::Empty => {
            ui.label(egui::RichText::new("正在准备预览…").size(12.0).color(C_DIM));
        }
        PreviewState::Loading => {
            ui.horizontal_wrapped(|ui| {
                ui.spinner();
                let (d, t) = prog;
                let text = if t > 0 {
                    let pct = (d as f64 / t as f64 * 100.0).clamp(0.0, 100.0);
                    format!("正在按需解码 {:.0}% · {} / {} …", pct, human(d), human(t))
                } else {
                    "正在读取…".to_string()
                };
                ui.label(egui::RichText::new(text).size(12.0).color(C_MUTED));
            });
        }
        PreviewState::Dir { children } => {
            ui.label(
                egui::RichText::new(format!("文件夹，包含 {} 项（在左侧列表里查看）", children))
                    .size(12.0)
                    .color(C_MUTED),
            );
        }
        PreviewState::TooBig(n) => {
            ui.label(
                egui::RichText::new(format!(
                    "文件较大（{}），不加载预览。\n可以先解压到文件夹再查看。",
                    human(*n)
                ))
                .size(12.0)
                .color(C_MUTED),
            );
        }
        PreviewState::Note(m) => {
            ui.label(egui::RichText::new(m).size(12.0).color(C_MUTED));
        }
        PreviewState::Error(e) => {
            ui.label(egui::RichText::new(e).size(12.0).color(Color32::from_rgb(0xb3, 0x2d, 0x2d)));
        }
        PreviewState::Text { text, enc, truncated } => {
            ui.horizontal_wrapped(|ui| {
                pv_chip(ui, &format!("文本 · {}", enc));
                if *truncated {
                    pv_chip(ui, "仅显示前 256 KB");
                }
            });
            ui.add_space(4.0);
            if text.is_empty() {
                ui.label(egui::RichText::new("空文件（0 字节）").size(12.0).color(C_DIM));
                return;
            }
            let h = ui.available_height().max(80.0);
            egui::ScrollArea::vertical()
                .id_salt("pv_text")
                .auto_shrink([false, false])
                .max_height(h)
                .show(ui, |ui| {
                    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                    ui.add(egui::Label::new(
                        egui::RichText::new(text.as_str())
                            .font(FontId::new(12.0, FontFamily::Monospace))
                            .color(C_FG),
                    ));
                });
        }
        PreviewState::Hex { text, shown, total } => {
            ui.horizontal_wrapped(|ui| {
                pv_chip(ui, &format!("二进制 · 显示前 {} / {} 字节", shown, total));
            });
            ui.add_space(4.0);
            let h = ui.available_height().max(80.0);
            egui::ScrollArea::both()
                .id_salt("pv_hex")
                .auto_shrink([false, false])
                .max_height(h)
                .show(ui, |ui| {
                    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                    ui.add(egui::Label::new(
                        egui::RichText::new(text.as_str())
                            .font(FontId::new(11.5, FontFamily::Monospace))
                            .color(C_FG),
                    ));
                });
        }
        PreviewState::Image { tex, w, h } => {
            ui.horizontal_wrapped(|ui| {
                pv_chip(ui, &format!("图片 · {} × {}", w, h));
            });
            ui.add_space(6.0);
            if let Some(t) = tex {
                let max_w = ui.available_width();
                let max_h = (ui.available_height() - 8.0).max(120.0);
                let s = (max_w / *w as f32).min(max_h / *h as f32).min(1.0);
                let size = Vec2::new((*w as f32 * s).max(1.0), (*h as f32 * s).max(1.0));
                ui.vertical_centered(|ui| {
                    ui.add(egui::Image::new(egui::load::SizedTexture::new(t.id(), size)));
                });
            }
        }
    }
}

fn type_name(name: &str) -> String {
    let name = name.trim_end_matches('/');
    let ext = Path::new(name)
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "" => "文件".into(),
        "exe" => "应用程序".into(),
        "dll" => "应用程序扩展".into(),
        "txt" => "TXT 文件".into(),
        "md" => "MD 文件".into(),
        "pdf" => "PDF 文档".into(),
        "doc" | "docx" => "Word 文档".into(),
        "xls" | "xlsx" => "Excel 表格".into(),
        "zip" | "fuck" => "压缩包".into(),
        "gz" | "tgz" => "GZ 压缩包".into(),
        "bin" => "BIN 文件".into(),
        other => format!("{} 文件", other.to_uppercase()),
    }
}

/// Extensions that should be treated as archives even when the header sniff fails (so that a
/// corrupt/truncated .fuck given on the command line shows "cannot open" instead of opening
/// the compress dialog).
fn has_archive_ext(p: &Path) -> bool {
    match p.extension().map(|e| e.to_string_lossy().to_lowercase()) {
        Some(ext) => matches!(ext.as_str(), "fuck" | "zip" | "tar" | "tgz" | "gz"),
        None => false,
    }
}

/// Window/taskbar icon: the same hand-drawn mark used for the .ico / Linux hicolor icons.
fn load_window_icon() -> Option<Arc<egui::IconData>> {
    let bytes = include_bytes!("../../../assets/icon/fuck_256.png");
    let img = image::load_from_memory(bytes).ok()?;
    let rgba = img.to_rgba8();
    let (width, height) = (rgba.width(), rgba.height());
    Some(Arc::new(egui::IconData { rgba: rgba.into_raw(), width, height }))
}

fn main() -> eframe::Result {
    // --version / --help: answer on stdout and exit without creating a window. Errors are
    // ignored on purpose (a Windows GUI-subsystem exe may have no console attached).
    if let Some(arg) = std::env::args_os().nth(1) {
        let a = arg.to_string_lossy();
        use std::io::Write as _;
        let mut out = std::io::stdout();
        match a.as_ref() {
            "--version" | "-V" => {
                let _ = writeln!(out, "fuck-gui {} (Fuck压缩 GUI)", env!("CARGO_PKG_VERSION"));
                std::process::exit(0);
            }
            "--help" | "-h" => {
                let _ = writeln!(
                    out,
                    "Fuck压缩 GUI\n\n用法: fuck-gui [压缩包 | 要压缩的文件/文件夹]\n  不带参数：启动图形界面\n  带归档路径：直接打开该归档\n  带普通文件/文件夹：打开压缩对话框\n  --version / -V   显示版本号\n  --help / -h      显示本帮助"
                );
                std::process::exit(0);
            }
            _ => {}
        }
    }
    let auto = std::env::var_os("FUCK_GUI_CTL").map(|v| !v.is_empty()).unwrap_or(false);
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([1040.0, 700.0])
        .with_min_inner_size([880.0, 560.0])
        .with_title("Fuck压缩")
        .with_app_id("fuck-gui")
        .with_active(!auto);
    if let Some(icon) = load_window_icon() {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        "Fuck压缩",
        options,
        Box::new(|cc| Ok(Box::new(FuckApp::new(cc)))),
    )
}
