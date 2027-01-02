//! Renderizado de emojis 3D a color (`COLRv1` de `Segoe UI Emoji` vía
//! DirectWrite + Direct2D) con caché en disco y LRU pequeño en memoria.
//!
//! Slint (`renderer-software`) solo dibuja capas planas `COLRv0`, por lo que en
//! cuadrícula grande los emojis de Windows 11 se ven planos. Direct2D + DirectWrite
//! sí dibuja los degradados 3D redondeados originales; los renderizamos bajo
//! demanda en un subproceso corto (`--emoji-worker`) que se cierra tras 1.5 s
//! sin uso para que `vermar.exe` nunca retenga en RAM ~30 MB de DLLs de
//! Direct2D/DirectWrite/WIC ni la tabla de `seguiemj.ttf`.

#[cfg_attr(windows, path = "direct2d.rs")]
#[cfg_attr(not(windows), path = "../linux/emoji.rs")]
mod renderer;

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::time::Duration;

use slint::{Image, Rgba8Pixel, SharedPixelBuffer};

use super::pixels;
use renderer::Renderer;

/// Tamaño lógico al que se dibuja cada emoji en la cuadrícula (40/50/60 px reales).
pub const EMOJI_LOGICAL: f32 = 40.0;
const MAX_IN_MEMORY: usize = 40;
const WORKER_IDLE_TIMEOUT: Duration = Duration::from_millis(1500);

struct EmojiJob {
    emoji: String,
    path: PathBuf,
    px: u32,
}

struct WorkerProc {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl WorkerProc {
    fn spawn() -> Option<Self> {
        let exe = std::env::current_exe().ok()?;
        let mut command = Command::new(exe);
        command
            .arg("--emoji-worker")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = command.spawn().ok()?;
        let stdin = child.stdin.take()?;
        let stdout = BufReader::new(child.stdout.take()?);
        Some(Self {
            child,
            stdin,
            stdout,
        })
    }

    fn render(&mut self, job: &EmojiJob) -> bool {
        let line = format!("{}\t{}\t{}\n", job.px, job.path.display(), job.emoji);
        if self.stdin.write_all(line.as_bytes()).is_err() || self.stdin.flush().is_err() {
            return false;
        }
        let mut ack = String::new();
        match self.stdout.read_line(&mut ack) {
            Ok(n) if n > 0 => ack.trim() == "ok",
            _ => false,
        }
    }

    fn shutdown(mut self) {
        drop(self.stdin);
        let _ = self.child.wait();
    }
}

pub struct EmojiCache {
    dir: Option<PathBuf>,
    px: Cell<u32>,
    memory: RefCell<Vec<(String, Image)>>,
    requested: RefCell<HashSet<String>>,
    jobs: Option<Sender<EmojiJob>>,
}

impl EmojiCache {
    pub fn new(dir: Option<PathBuf>, scale: f32, on_ready: fn(String)) -> Self {
        if let Some(d) = &dir {
            let _ = std::fs::create_dir_all(d);
        }
        let (tx, rx) = channel::<EmojiJob>();
        let spawned = std::thread::Builder::new()
            .name("emoji-icons".into())
            .spawn(move || {
                let mut worker: Option<WorkerProc> = None;
                loop {
                    let job = if worker.is_some() {
                        match rx.recv_timeout(WORKER_IDLE_TIMEOUT) {
                            Ok(j) => j,
                            Err(RecvTimeoutError::Timeout) => {
                                if let Some(w) = worker.take() {
                                    w.shutdown();
                                }
                                continue;
                            }
                            Err(RecvTimeoutError::Disconnected) => break,
                        }
                    } else {
                        match rx.recv() {
                            Ok(j) => j,
                            Err(_) => break,
                        }
                    };

                    if worker.is_none() {
                        worker = WorkerProc::spawn();
                    }
                    let mut ok = false;
                    if let Some(w) = worker.as_mut() {
                        ok = w.render(&job);
                        if !ok {
                            // Si el subproceso se cerró inesperadamente, reintentar una vez.
                            if let Some(old) = worker.take() {
                                old.shutdown();
                            }
                            worker = WorkerProc::spawn();
                            if let Some(w2) = worker.as_mut() {
                                ok = w2.render(&job);
                            }
                        }
                    }
                    if ok {
                        let emoji = job.emoji;
                        let _ = slint::invoke_from_event_loop(move || on_ready(emoji));
                    }
                }
                if let Some(w) = worker.take() {
                    w.shutdown();
                }
            })
            .is_ok();

        Self {
            dir,
            px: Cell::new(emoji_px(scale)),
            memory: RefCell::new(Vec::new()),
            requested: RefCell::new(HashSet::new()),
            jobs: spawned.then_some(tx),
        }
    }

    pub fn set_scale(&self, scale: f32) -> bool {
        let px = emoji_px(scale);
        if px == self.px.get() {
            return false;
        }
        self.px.set(px);
        self.memory.borrow_mut().clear();
        self.requested.borrow_mut().clear();
        true
    }

    pub fn clear_memory(&self) {
        self.memory.borrow_mut().clear();
        self.memory.borrow_mut().shrink_to_fit();
        self.requested.borrow_mut().clear();
    }

    /// Devuelve el PNG 3D ya decodificado si existe en memoria o disco; si no,
    /// encola su renderizado y devuelve `None` (la celda usa texto entretanto).
    pub fn get(&self, emoji: &str) -> Option<Image> {
        {
            let mut memory = self.memory.borrow_mut();
            if let Some(pos) = memory.iter().position(|(k, _)| k == emoji) {
                let entry = memory.remove(pos);
                let img = entry.1.clone();
                memory.push(entry);
                return Some(img);
            }
        }
        let px = self.px.get();
        let path = self.dir.as_ref()?.join(file_name(emoji, px));
        if let Some(img) = read_png(&path) {
            let mut memory = self.memory.borrow_mut();
            if memory.len() >= MAX_IN_MEMORY {
                memory.remove(0);
            }
            memory.push((emoji.to_string(), img.clone()));
            return Some(img);
        }
        if self.requested.borrow_mut().insert(emoji.to_string())
            && let Some(tx) = &self.jobs
        {
            let _ = tx.send(EmojiJob {
                emoji: emoji.to_string(),
                path,
                px,
            });
        }
        None
    }
}

fn emoji_px(scale: f32) -> u32 {
    (EMOJI_LOGICAL * scale.clamp(1.0, 4.0)).round() as u32
}

fn file_name(emoji: &str, px: u32) -> String {
    let mut name = String::new();
    for (i, ch) in emoji.chars().enumerate() {
        if i > 0 {
            name.push('_');
        }
        use std::fmt::Write;
        let _ = write!(name, "{:x}", ch as u32);
    }
    format!("{name}-{px}-v1.png")
}

fn read_png(path: &std::path::Path) -> Option<Image> {
    let bytes = std::fs::read(path).ok()?;
    let (w, h, px) = pixels::decode_png(&bytes)?;
    let buffer = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&px, w, h);
    Some(Image::from_rgba8(buffer))
}

/// Modo subproceso (`vermar --emoji-worker`): renderiza emojis `COLRv1`
/// en un proceso corto que se cierra al terminar para no cargar DLLs ni fuentes
/// en la memoria del proceso principal.
pub fn run_emoji_worker() {
    let Some(mut renderer) = Renderer::new() else {
        return;
    };
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    let mut line = String::new();
    let mut reader = BufReader::new(stdin.lock());
    while reader.read_line(&mut line).unwrap_or(0) > 0 {
        let trimmed = line.trim_end_matches(['\r', '\n']);
        let mut parts = trimmed.splitn(3, '\t');
        let ok = match (parts.next(), parts.next(), parts.next()) {
            (Some(px_s), Some(path_s), Some(emoji)) => px_s
                .parse::<u32>()
                .ok()
                .and_then(|px| {
                    render_to_disk(
                        &mut renderer,
                        &EmojiJob {
                            emoji: emoji.to_string(),
                            path: PathBuf::from(path_s),
                            px,
                        },
                    )
                })
                .is_some(),
            _ => false,
        };
        let msg = if ok { "ok\n" } else { "err\n" };
        if out.write_all(msg.as_bytes()).is_err() || out.flush().is_err() {
            break;
        }
        line.clear();
    }
}

fn render_to_disk(renderer: &mut Renderer, job: &EmojiJob) -> Option<()> {
    let raw = renderer.render(&job.emoji, job.px)?;
    let icon = pixels::normalize(&raw, job.px);
    let png = pixels::encode_png(icon.width, icon.height, &icon.px)?;
    let tmp = job.path.with_extension("tmp");
    std::fs::write(&tmp, png).ok()?;
    std::fs::rename(tmp, &job.path).ok()
}
