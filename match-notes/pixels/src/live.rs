use super::*;
use serde_json::json;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
#[path = "../matcher.rs"]
mod matcher;
use windows_capture::{
    capture::{Context, GraphicsCaptureApiHandler},
    frame::Frame,
    graphics_capture_api::InternalCaptureControl,
    settings::*,
};
type ErrBox = Box<dyn std::error::Error + Send + Sync>;
type Res<T> = std::result::Result<T, ErrBox>;
type Hit = (u32, String, u32);

fn recording_limit_reached(elapsed: Duration) -> bool {
    elapsed >= Duration::from_secs(6 * 60 * 60)
}

#[test]
fn recording_timeout_is_six_hours() {
    assert!(!recording_limit_reached(Duration::from_secs(3600)));
    assert!(!recording_limit_reached(Duration::from_millis(21_599_999)));
    assert!(recording_limit_reached(Duration::from_secs(21_600)));
    assert!(recording_limit_reached(Duration::from_secs(21_601)));
}

struct Index {
    frames: Vec<(usize, Vec<u8>)>,
    features: matcher::Catalog,
    cards: Vec<(u32, String)>,
}

// Mean RGB in 12x12 cells of the artwork, excluding the name, cost and stats.
fn descriptor(buf: &[u8], stride: usize) -> Vec<u8> {
    let mut v = [0_f32; 432];
    for y in 0..96 {
        let line = &buf[(38 + y) * stride + 25 * 4..][..84 * 4];
        for (x, p) in line.as_chunks::<4>().0.iter().enumerate() {
            let offset = (y / 8 * 12 + x / 7) * 3;
            for c in 0..3 {
                v[offset + c] += p[c] as f32;
            }
        }
    }
    let mean = v.iter().sum::<f32>() / 432.;
    let norm = v
        .iter()
        .map(|n| (n - mean).powi(2))
        .sum::<f32>()
        .sqrt()
        .max(1.);
    v.iter()
        .flat_map(|n| ((n - mean) / norm).to_le_bytes())
        .collect()
}

// Small tiles in the opaque title band, independent of the exterior background.
fn title_tiles(buf: &[u8], stride: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(162);
    for y in (16..28).step_by(4) {
        for x in (32..104).step_by(4) {
            let mut rgb = [0u16; 3];
            for j in y..y + 4 {
                for i in x..x + 4 {
                    let p = &buf[j * stride + i * 4..];
                    for c in 0..3 {
                        rgb[c] += p[c] as u16;
                    }
                }
            }
            out.extend(rgb.map(|c| (c / 16) as u8));
        }
    }
    out
}

pub fn pack_index() -> Result<()> {
    let dir = std::env::current_exe()?.parent().unwrap().join("../..");
    let source = rusqlite::Connection::open_with_flags(
        dir.join("notes-cards.sqlite3"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )?;
    let mut db = rusqlite::Connection::open(dir.join("notes-index.sqlite3"))?;
    let tx = db.transaction()?;
    tx.execute_batch("DROP TABLE IF EXISTS cards;CREATE TABLE cards(id INTEGER PRIMARY KEY,name TEXT NOT NULL,features BLOB NOT NULL CHECK(length(features)=1728), frame BLOB);")?;
    let mut stmt = source.prepare("select name,png from cards where id=?1")?;
    let mut refs = Vec::new();
    for line in include_str!("../../card_ids.txt").lines() {
        let id: u32 = line.trim().parse()?;
        let (name, png): (String, Vec<u8>) =
            stmt.query_row([id], |r| Ok((r.get(0)?, r.get(1)?)))?;
        let image = image::load_from_memory(&png)?
            .resize_exact(133, 168, image::imageops::FilterType::Triangle)
            .to_rgba8();
        let desc = descriptor(&image, 532);
        refs.push((id, matcher::decode(&desc), title_tiles(&image, 532)));
        tx.execute(
            "insert into cards(id,name,features) values(?1,?2,?3)",
            rusqlite::params![id, name, desc],
        )?;
    }
    let catalog = matcher::Catalog::new(refs.iter().map(|r| r.1).collect());
    for (id, art, tiles) in refs {
        if catalog.closest(&art) == 0 {
            tx.execute(
                "update cards set frame=?1 where id=?2",
                rusqlite::params![tiles, id],
            )?;
        }
    }
    tx.commit()?;
    db.execute_batch("vacuum")?;
    Ok(())
}

/// Validate the on-disk descriptors independently of the optional Japanese OCR engine.
pub fn check_layout() -> Result<()> {
    Index::load().map_err(|e| e.to_string())?;
    println!("OK");
    Ok(())
}

pub fn verify() -> Result<()> {
    let idx = Index::load().map_err(|e| e.to_string())?;
    if idx.cards.len() != include_str!("../../card_ids.txt").lines().count() {
        return Err("カードデータが不足しています。再インストールしてください。".into());
    }
    ocr::Reader::new(idx.cards).map_err(|_| "日本語の文字認識が使えません。Windowsの設定で日本語の言語機能「光学式文字認識」を追加してください。")?;
    println!("OK");
    Ok(())
}
impl Index {
    fn load() -> Res<Self> {
        #[cfg(not(test))]
        let exe = std::env::current_exe()?;
        #[cfg(not(test))]
        let dir = exe.parent().ok_or("missing directory")?;
        #[cfg(test)]
        let dir =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../build/notes-rust/release");
        let mut descriptors = Vec::new();
        let db = rusqlite::Connection::open_with_flags(
            dir.join("../../notes-index.sqlite3"),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )?;
        let has_frame: bool = db.query_row(
            "select exists(select 1 from pragma_table_info('cards') where name='frame')",
            [],
            |r| r.get(0),
        )?;
        let mut stmt = db.prepare(if has_frame {
            "select id,name,features,frame from cards order by id"
        } else {
            "select id,name,features,null from cards order by id"
        })?;
        let mut frames = Vec::new();
        let mut rows = stmt.query([])?;
        let mut cards = Vec::new();
        while let Some(row) = rows.next()? {
            let features: Vec<u8> = row.get(2)?;
            if features.len() != 1728 {
                return Err("invalid descriptor".into());
            }
            if let Some(tiles) = row.get::<_, Option<Vec<u8>>>(3)? {
                if tiles.len() != 162 {
                    return Err("invalid title tiles".into());
                }
                frames.push((cards.len(), tiles));
            }
            cards.push((row.get(0)?, row.get(1)?));
            if cards.len() > 4096 {
                return Err("too many cards".into());
            }
            descriptors.push(matcher::decode(&features));
        }
        if cards.is_empty() {
            return Err("empty catalog".into());
        }
        Ok(Self {
            frames,
            features: matcher::Catalog::new(descriptors),
            cards,
        })
    }
    fn lookup(&mut self, art: &[u8], stride: usize) -> Res<Option<Hit>> {
        let q = matcher::decode(&descriptor(art, stride));
        #[cfg(test)]
        let code = if std::env::var_os("NOTES_FORCE_PORTABLE").is_some() {
            matcher::portable(&q, &self.features.rows)
        } else {
            self.features.closest(&q)
        };
        #[cfg(not(test))]
        let code = self.features.closest(&q);
        Ok(self.resolve_hit(self.with_title(code, &q, art, stride)))
    }
    fn with_title(&self, code: u32, q: &matcher::Row, pixels: &[u8], stride: usize) -> u32 {
        if code != 0 {
            return code;
        }
        let mut observed = None;
        let (mut best, mut next, mut id, mut n) = (u32::MAX, u32::MAX, 0, 0);
        for (i, tiles) in &self.frames {
            let score: f32 = self.features.rows[*i]
                .iter()
                .zip(q)
                .map(|(a, b)| a * b)
                .sum();
            if score < 0.94 {
                continue;
            }
            let sample = observed.get_or_insert_with(|| title_tiles(pixels, stride));
            let error: u32 = sample
                .iter()
                .zip(tiles)
                .map(|(a, b)| a.abs_diff(*b) as u32)
                .sum();
            n += 1;
            if error < best {
                next = best;
                best = error;
                id = *i;
            } else {
                next = next.min(error);
            }
        }
        // Two plausible artworks, close absolute match and clear separation; otherwise abstain.
        if n >= 2 && best <= 162 * 12 && next - best >= 162 * 8 {
            ((id as u32) + 1) | (940 << 16)
        } else {
            0
        }
    }
    fn resolve_hit(&self, code: u32) -> Option<Hit> {
        if code == 0 {
            return None;
        }
        let (id, name) = &self.cards[(code & 65535) as usize - 1];
        Some((*id, name.clone(), code >> 16))
    }
    fn thumbnail_row(&self, pixels: &[u8]) -> [u32; 3] {
        let q = [0, 5, 10].map(|x| matcher::decode(&descriptor(&pixels[x * 4..], 572)));
        #[cfg(test)]
        let codes = if std::env::var_os("NOTES_FORCE_PORTABLE").is_some() {
            q.each_ref()
                .map(|v| matcher::portable(v, &self.features.rows))
        } else {
            self.features.three(&q)
        };
        #[cfg(not(test))]
        let codes = self.features.three(&q);
        std::array::from_fn(|i| self.with_title(codes[i], &q[i], &pixels[i * 5 * 4..], 572))
    }
}

mod evo;
mod outcome;
mod presentation;
struct Live {
    flags: Flags,
    start: Instant,
    deadline: Instant,
    count: u64,
    board: bool,
    next_probe: u64,
    next_result: u64,
    next_turn: u64,
    next_ocr: u64,
    next_order: u64,
    list_check: Option<u64>,
    log_check: Option<u64>,
    last: Vec<Vec<u8>>,
    mulligan: mulligan::Mulligan,
    hit: Option<Hit>,
    pending: Option<(u32, i32)>,
    active: Option<(u32, i32)>,
    last_seen: u64,
}
struct Flags {
    tx: SyncSender<Packet>,
    hwnd: u32,
    pid: u32,
    index: Index,
    done: Arc<AtomicBool>,
}
const REF_W: usize = 960;
const REF_H: usize = 530;
fn axis(i: usize, scale: usize, size: usize, reference: usize) -> f32 {
    (((i as f32 + 0.5) * size as f32 / (reference * scale) as f32) - 0.5)
        .clamp(0., size.saturating_sub(1) as f32)
}
fn crop(src: &[u8], width: usize, height: usize, pitch: usize, rect: [usize; 4]) -> Vec<u8> {
    let [x, y, w, h] = rect;
    let mut out = Vec::with_capacity(w * h * 4);
    for j in y..y + h {
        let line = &src[((2 * j + 1) * height / (2 * REF_H)) * pitch..];
        for i in x..x + w {
            let k = ((2 * i + 1) * width / (2 * REF_W)) * 4;
            out.extend_from_slice(&line[k..k + 4]);
        }
    }
    out
}
fn dirty(last: &mut Vec<u8>, now: Vec<u8>) -> bool {
    if last.len() == now.len() && changes(last, &now) == 0 {
        return false;
    }
    *last = now;
    true
}
fn check(hwnd: u32, pid: u32) -> Res<()> {
    let w = windows_capture::window::Window::from_raw_hwnd(hwnd as usize as _);
    #[link(name = "user32")]
    unsafe extern "system" {
        fn IsIconic(hwnd: usize) -> i32;
    }
    // SAFETY: IsIconic only queries the selected handle.
    if !w.is_valid()
        || w.process_id()? != pid
        || w.title()? != "ShadowverseWB"
        || unsafe { IsIconic(hwnd as usize) } != 0
    {
        return Err("game closed or minimized".into());
    }
    Ok(())
}

impl GraphicsCaptureApiHandler for Live {
    type Flags = Flags;
    type Error = ErrBox;
    fn new(ctx: Context<Flags>) -> Res<Self> {
        Ok(Self::begin(ctx.flags))
    }
    fn on_frame_arrived(&mut self, frame: &mut Frame, control: InternalCaptureControl) -> Res<()> {
        let now = Instant::now();
        if self.flags.done.load(Ordering::Relaxed) || recording_limit_reached(self.start.elapsed())
        {
            control.stop();
            return Ok(());
        }
        if now + Duration::from_millis(6) < self.deadline {
            return Ok(());
        }
        self.deadline =
            (self.deadline + Duration::from_nanos(16_666_667)).max(now - Duration::from_millis(10));
        check(self.flags.hwnd, self.flags.pid)?;
        let (w, h) = (frame.width() as usize, frame.height() as usize);
        if w < 320 || h < 180 {
            return Ok(());
        }
        let mut mapped = frame.buffer()?;
        let pitch = mapped.row_pitch() as usize;
        let src = mapped.as_raw_buffer();
        if pitch < w * 4 || src.len() < pitch * h {
            return Err("short GPU frame".into());
        }
        self.analyze(src, w, h, pitch, self.start.elapsed().as_millis() as u64)
    }
}
impl Live {
    fn begin(flags: Flags) -> Self {
        let now = Instant::now();
        Self {
            flags,
            start: now,
            deadline: now,
            count: 0,
            board: false,
            next_probe: 0,
            next_result: 0,
            next_turn: 0,
            next_ocr: 0,
            next_order: 0,
            list_check: None,
            log_check: None,
            last: vec![vec![]; 7],
            mulligan: Default::default(),
            hit: None,
            pending: None,
            active: None,
            last_seen: 0,
        }
    }
    fn analyze(&mut self, src: &[u8], w: usize, h: usize, pitch: usize, ms: u64) -> Res<()> {
        let get = |rect| crop(src, w, h, pitch, rect);
        self.count += 1;

        let (selecting, hand) = self.mulligan.scan(ms, &get, &mut self.flags.index)?;
        // Wait for the three horizontal menu bars before interpreting the turn button.
        if !self.board && !selecting {
            let icon = get([36, 29, 22, 46]);
            let rows: Vec<bool> = icon
                .chunks_exact(88)
                .map(|row| {
                    row.chunks_exact(4)
                        .filter(|p| p[0] > 165 && p[1] > 150 && p[2] > 115)
                        .count()
                        >= 17
                })
                .collect();
            let starts: Vec<_> = rows
                .windows(2)
                .enumerate()
                .filter_map(|(i, v)| (!v[0] && v[1]).then_some(i))
                .collect();
            self.board = starts
                .windows(3)
                .any(|r| (7..=10).contains(&(r[1] - r[0])) && (7..=10).contains(&(r[2] - r[1])));
        }
        if !self.board || !presentation::thumbnail(&get) {
            self.hit = None;
            self.last[4].clear();
        } else if dirty(&mut self.last[4], get([770, 34, 143, 198])) {
            self.hit = None;
            for y in [0, 5, 10, 15, 20, 25, 30] {
                let row = &self.last[4][y * 572..];
                for code in self.flags.index.thumbnail_row(row) {
                    let candidate = self.flags.index.resolve_hit(code);
                    if candidate.as_ref().map(|v| v.2) > self.hit.as_ref().map(|v| v.2) {
                        self.hit = candidate;
                    }
                }
            }
        }
        let tint = get([836, 239, 72, 29]);
        let diff = tint
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| p[0] as i32 - p[2] as i32)
            .sum::<i32>()
            / (72 * 29);
        let key = self
            .hit
            .as_ref()
            .filter(|_| diff.abs() > 30)
            .map(|h| (h.0, diff.signum()));
        let mut play = None;
        if let Some(k) = key {
            if self.pending == key && self.active != key && ms - self.last_seen < 600 {
                play = Some((
                    if k.1 > 0 { "相手" } else { "自分" },
                    self.hit.clone().unwrap(),
                ));
                self.active = key;
            }
            self.last_seen = ms;
        } else if ms - self.last_seen > 450 {
            self.active = None;
        }
        self.pending = key;
        if selecting || self.mulligan.started() || play.is_some() {
            self.next_order = u64::MAX;
        }
        let order = if ms >= self.next_order {
            let detected = order::detect(src, w, h, pitch);
            self.next_order = if detected.is_some() {
                u64::MAX
            } else {
                ms + 100
            };
            detected
        } else {
            None
        };
        let aux = order.is_some() || ms >= self.next_ocr;
        if aux {
            self.next_ocr = ms + 1500;
        }
        // Check the list header before copying a full-resolution OCR input.
        let left = get([90, 143, 45, 3]);
        let right = get([320, 143, 45, 3]);
        let blue = |p: &[u8]| {
            p.as_chunks::<4>()
                .0
                .iter()
                .map(|v| v[2] as i32)
                .sum::<i32>()
                / 135
        };
        let panel = self.board
            && (blue(&left) - blue(&right)).abs() > 45
            && blue(&left).max(blue(&right)) > 135;
        let closed = !panel && !self.last[5].is_empty();
        let list = if !panel {
            self.last[5].clear();
            self.list_check = None;
            false
        } else if dirty(&mut self.last[5], get([48, 120, 443, 349])) {
            self.list_check = Some(ms + 120);
            true
        } else if self.list_check.is_some_and(|due| ms >= due) {
            self.list_check = None;
            true
        } else {
            false
        };
        let mut probe = Probe::default();
        probe.closed = closed;
        probe.mulligan = selecting && (aux || hand.is_some());
        if self.board && !selecting && ms >= self.next_probe {
            self.next_probe = ms + 48;
            if ms >= self.next_turn {
                self.next_turn = ms + 120;
                probe.sample_turn = true;
            }
            let blue = |p: &[u8]| p[2] > 135 && p[2].saturating_sub(p[0]) > 65;
            let button = get([840, 220, 66, 55]);
            let pixels = || button.chunks_exact(4);
            let white = pixels()
                .filter(|p| p[0] > 200 && p[1] > 180 && p[2] > 155)
                .count();
            if white > 45 {
                if pixels().filter(|p| blue(p)).count() > 1800 {
                    probe.side = Some("自分")
                } else if pixels()
                    .filter(|p| p[0] > 100 && p[0].saturating_sub(p[2]) > 55)
                    .count()
                    > 1600
                {
                    probe.side = Some("相手")
                }
            }
            probe.kind = evo::candidate(src, w, h, pitch);
            probe.enlarged = probe.kind.is_some();
            if probe.side.is_some() {
                let title = get([405, 130, 165, 20]);
                let crystal = title
                    .chunks_exact(4)
                    .filter(|p| p[0] > 160 && p[1] > 105 && p[2] < 155)
                    .count()
                    > 400;
                probe.gem = presentation::center(&get);
                if probe.gem {
                    probe.artwork = presentation::art(src, w, h, pitch, &mut self.flags.index)?;
                    probe.center = true;
                } else {
                    probe.center = crystal;
                }
            } else {
                let log_open = get([54, 82, 98, 21])
                    .chunks_exact(4)
                    .filter(|p| blue(p))
                    .count()
                    > 1700;
                if !log_open {
                    self.log_check = None;
                    self.last[6].clear();
                } else if dirty(&mut self.last[6], get([65, 115, 378, 355])) {
                    probe.log = true;
                    self.log_check = Some(ms + 120);
                } else if self.log_check.is_some_and(|due| ms >= due) {
                    probe.log = true;
                    self.log_check = None;
                }
            }
        }
        if self.board && ms >= self.next_result {
            self.next_result = ms + 220;
            probe.outcome = outcome::detect(src, w, h, pitch);
        }
        let img = if probe.outcome.is_some()
            || probe.mulligan
            || aux
            || list
            || probe.enlarged
            || probe.center
            || probe.log
        {
            let mut data = Vec::with_capacity(w * h * 4);
            for line in src.chunks_exact(pitch).take(h) {
                data.extend_from_slice(&line[..w * 4]);
            }
            Some(ocr::Image { data, w, h })
        } else {
            None
        };
        let packet = Packet {
            probe,
            count: self.count,
            ms,
            hand,
            play,
            img,
            aux,
            order,
        };
        if packet.probe.closed
            || packet.probe.side.is_some()
            || packet.hand.is_some()
            || packet.play.is_some()
            || packet.img.is_some()
        {
            self.flags.tx.send(packet)?;
        } else if let Err(std::sync::mpsc::TrySendError::Disconnected(_)) =
            self.flags.tx.try_send(packet)
        {
            return Err("log worker stopped".into());
        }

        Ok(())
    }
}

fn desktop() -> bool {
    std::env::args().nth(1).as_deref() == Some("--desktop")
}
pub(super) fn root() -> Result<std::path::PathBuf> {
    if desktop()
        && let Some(path) = std::env::var_os("NOTES_TRIAL")
    {
        return Ok(path.into());
    }
    Ok(
        std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or("LOCALAPPDATA")?)
            .join("SWB-MatchNotes"),
    )
}
pub fn run(hwnd: u32, pid: u32, record: bool) -> Result<()> {
    let folder = root()?;
    let _guard = if record {
        std::fs::create_dir_all(&folder)?;
        let file = std::fs::File::create(folder.join("capture.lock"))?;
        file.try_lock().map_err(|_| "Already recording")?;
        if desktop() {
            for f in ["stop", "ready", "active"] {
                let path = folder.join(f);
                if path.exists() {
                    std::fs::remove_file(path)?;
                }
            }
        }
        Some(file)
    } else {
        None
    };
    let done = Arc::new(AtomicBool::new(false));
    let index = Index::load().map_err(|e| e.to_string())?;
    let cards = index.cards.clone();
    let (tx, rx) = sync_channel(8);
    let worker = std::thread::spawn(move || process(rx, cards, record));
    let flags = Flags {
        tx,
        hwnd,
        pid,
        index,
        done: done.clone(),
    };
    let window = windows_capture::window::Window::from_raw_hwnd(hwnd as usize as _);
    let settings = Settings::new(
        window,
        CursorCaptureSettings::WithoutCursor,
        // Only request a borderless session; Windows retains the final say.
        if windows_capture::graphics_capture_api::GraphicsCaptureApi::is_border_settings_supported()
            .unwrap_or(false)
        {
            DrawBorderSettings::WithoutBorder
        } else {
            DrawBorderSettings::Default
        },
        SecondaryWindowSettings::Exclude,
        MinimumUpdateIntervalSettings::Custom(Duration::from_millis(1)),
        DirtyRegionSettings::Default,
        ColorFormat::Rgba8,
        flags,
    );
    let capture = Live::start_free_threaded(settings).map_err(|e| e.to_string())?;
    if !desktop() {
        let flag = done.clone();
        std::thread::spawn(move || {
            let _ = io::stdin().read(&mut [0]);
            flag.store(true, Ordering::Relaxed);
        });
    }
    let style = std::env::var("NOTES_FRAME").unwrap_or_else(|_| "pearl".into());
    let mut frame = border::Border::new(hwnd, &style);
    let start = Instant::now();
    while !done.load(Ordering::Relaxed) && !worker.is_finished() && !capture.is_finished() {
        if let Some(b) = &mut frame {
            b.tick();
        }
        std::thread::sleep(Duration::from_millis(50));
        if check(hwnd, pid).is_err()
            || recording_limit_reached(start.elapsed())
            || (desktop() && folder.join("stop").exists())
        {
            break;
        }
    }
    drop(frame);
    let stopped = capture.stop();
    worker
        .join()
        .map_err(|_| "log worker panicked")?
        .map_err(|e| e.to_string())?;
    stopped.map_err(|e| e.to_string())?;
    Ok(())
}
mod border;
mod history;
mod mulligan;
mod ocr;
mod order;
use serde_json::Value;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
#[derive(Default)]
struct Probe {
    closed: bool,
    mulligan: bool,
    side: Option<&'static str>,
    sample_turn: bool,
    center: bool,
    gem: bool,
    artwork: Option<Hit>,
    kind: Option<&'static str>,
    outcome: Option<&'static str>,
    enlarged: bool,
    log: bool,
}
#[derive(Default)]
struct Turns {
    active: Option<&'static str>,
    pending: Option<&'static str>,
    numbers: [u32; 2],
}
impl Turns {
    fn observe(&mut self, side: &'static str, animation: bool) -> bool {
        let stable = animation || self.pending == Some(side);
        self.pending = Some(side);
        if !stable || self.active == Some(side) {
            return false;
        }
        self.active = Some(side);
        self.numbers[usize::from(side == "相手")] += 1;
        true
    }
    fn number(&self, side: &str) -> u32 {
        self.numbers[usize::from(side == "相手")]
    }
}
struct Packet {
    probe: Probe,
    count: u64,
    ms: u64,
    hand: Option<mulligan::Update>,
    play: Option<(&'static str, Hit)>,
    img: Option<ocr::Image>,
    aux: bool,
    order: Option<&'static str>,
}
fn event(ms: u64, side: &str, action: &str, id: u32, name: &str, memo: &str) -> Value {
    let origin = if (90_000_000..100_000_000).contains(&id) {
        "生成"
    } else if id != 0 && matches!(action, "初手" | "交換" | "キープ" | "交換後" | "ドロー")
    {
        "デッキ"
    } else {
        "不明"
    };
    json!({"ms":ms,"side":side,"turn":0,"action":action,"card":id,"name":name,"origin":origin,"memo":memo})
}
fn process(rx: Receiver<Packet>, cards: Vec<(u32, String)>, record: bool) -> Res<()> {
    let destination = if record {
        Some(root().map_err(|e| e.to_string())?)
    } else {
        None
    };
    process_to(rx, cards, destination, &mut io::stdout())
}
fn process_to(
    rx: Receiver<Packet>,
    cards: Vec<(u32, String)>,
    destination: Option<std::path::PathBuf>,
    out: &mut impl Write,
) -> Res<()> {
    let mut reader = ocr::Reader::new(cards)?;
    let mut hist = None;
    let mut seeking_classes = true;
    let mut previous_order = None;
    let mut last = 0;
    let mut counts = std::collections::HashMap::new();
    let mut provisional = std::collections::HashMap::<_, Vec<(usize, u64)>>::new();
    let mut seen = std::collections::HashMap::new();
    let mut turns = Turns::default();
    let mut transition = None;
    let mut central = None;
    let mut evolution = None;
    let mut evo_pair = presentation::Pair::default();
    let mut center_pair = presentation::Pair::default();
    let mut verdict = Verdict::default();
    let mut previous_draws = Vec::new();
    let mut last_log = 0;
    let mut confirmed_draws = std::collections::HashSet::new();
    while let Ok(Packet {
        probe,
        count,
        ms,
        hand,
        play,
        img,
        aux,
        order,
    }) = rx.recv()
    {
        if probe.closed {
            reader.clear_list();
        }
        last = ms;
        if let Some(root) = &destination
            && hist.is_none()
        {
            hist = Some(history::History::open(root.clone())?);
            if desktop() {
                std::fs::write(root.join("ready"), std::process::id().to_string())?;
            }
        }
        if let (Some(h), Some(first)) = (hist.as_mut(), order) {
            h.set_order(first)?;
        }
        let mut events = vec![];
        if probe.sample_turn && probe.side.is_none() {
            transition = None;
        }
        if probe.sample_turn
            && let Some(side) = probe.side
        {
            // Evolution flashes briefly tint the button blue. Require a sustained
            // switch after the initial turn instead of counting a flash twice.
            let change = turns.active.is_some_and(|s| s != side);
            if !change {
                transition = None;
            }
            let since = if change {
                *transition.get_or_insert(ms)
            } else {
                ms
            };
            if (!change || probe.enlarged || ms - since >= 300)
                && turns.observe(side, probe.center || probe.enlarged || change)
            {
                let mut marker = event(ms, side, "ターン開始", 0, "", "");
                marker["turn"] = json!(turns.number(side));
                events.push(marker);
                transition = None;
            }
        }
        if hand.is_some() || play.is_some() {
            seeking_classes = false;
        }
        if let Some(hand) = hand {
            events.extend(hand.events(ms));
        }
        if let Some(img) = &img {
            if let Some(label) = probe.outcome
                && !verdict.done
            {
                let result = if label == "候補" {
                    outcome::read(img, &reader.engine)?
                } else {
                    Some(label)
                };
                if let Some(label) = result
                    && let Some(result) = verdict.read(&[label.to_owned()], ms)
                    && let Some(h) = hist.as_mut()
                {
                    h.set_result(result)?;
                }
            }
            if probe.mulligan
                && let Some(h) = hist.as_mut()
                && let Some(first) = reader.mulligan_order(img)?
            {
                if previous_order == Some(first) {
                    h.verified_order(first)?;
                }
                previous_order = Some(first);
            }
            if let Some(kind) = probe.kind
                && let Some(side) = probe.side.or(turns.active)
                && !evolution.is_some_and(|(s, _, t)| s == side && ms - t < 700)
            {
                let (id, name) = reader
                    .enlarged(img)?
                    .unwrap_or_else(|| (0, "不明なカード".to_owned()));
                if let Some(start) = evo_pair.confirmed(side, id, kind, ms) {
                    if !evolution.is_some_and(|(s, c, t)| s == side && c == id && ms - t < 2500) {
                        let mut e = event(start, side, kind, id, &name, "進化演出");
                        e["turn"] = json!(turns.number(side));
                        events.push(e);
                    }
                    evolution = Some((side, id, ms));
                }
            }
            if probe.log {
                let draws = reader.public_draws(img)?;
                for (side, id, name) in &draws {
                    if ms.saturating_sub(last_log) <= 800
                        && previous_draws.contains(&(*side, *id, name.clone()))
                        && confirmed_draws.insert((*side, *id))
                    {
                        let mut e = event(ms, side, "ドロー", *id, name, "バトルログで初確認");
                        e["turn"] = json!(turns.number(side));
                        events.push(e);
                    }
                }
                previous_draws = draws;
                last_log = ms;
            }
            if probe.log
                && let Some(h) = hist.as_mut()
                && let Some(first) = reader.log_order(img)?
            {
                h.verified_order(first)?;
            }
            if probe.center
                && let Some(side) = probe.side
                && let Some(((id, name, action), corroborated)) =
                    reader.central(img, probe.artwork)?
                && (probe.gem || action == "結晶")
                && let Some(start) = center_pair.confirmed(side, id, action, ms).or_else(|| {
                    (corroborated && probe.gem && side == "自分" && turns.active == Some(side))
                        .then_some(ms)
                })
            {
                if !central.is_some_and(|(s, c, t)| {
                    s == side && (c == id || id == 0 || c == 0) && ms - t < 850
                }) {
                    let old = counts.entry((side, id, action)).or_insert(0);
                    *old += 1;
                    if let Some((i, _)) = provisional
                        .get_mut(&(side, id))
                        .filter(|q| q.last().is_some_and(|(_, t)| ms - t < 1600))
                        .and_then(Vec::pop)
                        && let Some(h) = hist.as_mut()
                    {
                        h.confirm(i, action)?;
                    } else {
                        let mut e = event(start, side, action, id, &name, "中央表示");
                        e["turn"] = json!(turns.number(side));
                        events.push(e);
                    }
                }
                central = Some((side, id, ms));
            }
        }
        if let Some((side, (id, name, score))) = play
            && !central.is_some_and(|(s, c, t)| s == side && c == id && ms - t < 1600)
        {
            if let Some(h) = hist.as_ref() {
                provisional
                    .entry((side, id))
                    .or_default()
                    .push((h.len() + events.len(), ms));
            }
            events.push(event(
                ms,
                side,
                "プレイ",
                id,
                &name,
                &format!("右上の表示から推定 類似度 {:.3}", score as f32 / 1000.),
            ));
        }
        if let Some(e) = events.last_mut()
            && e["action"] == "プレイ"
        {
            e["turn"] = json!(turns.number(e["side"].as_str().unwrap()));
        }
        if let Some(img) = img {
            if aux
                && seeking_classes
                && let Some(h) = hist.as_mut()
                && let Some(pair) = reader.classes(&img)?
            {
                h.set_classes(pair)?;
                seeking_classes = false;
            }
            for (side, id, name, total, action) in reader.rows(&img)? {
                let old = counts.entry((side, id, action)).or_insert(0);
                while *old < total {
                    *old += 1;
                    if let Some((i, _)) = provisional.get_mut(&(side, id)).and_then(Vec::pop)
                        && let Some(h) = hist.as_mut()
                    {
                        if i < h.len() {
                            h.confirm(i, action)?;
                        } else {
                            events[i - h.len()]["action"] = json!(action);
                        }
                        continue;
                    }
                    events.push(event(
                        ms,
                        side,
                        action,
                        id,
                        &name,
                        &format!("プレイ一覧 累計{}枚目", *old),
                    ));
                }
            }
            if aux {
                let labels = reader.labels(&img)?;
                if let Some(result) = verdict.read(&labels, ms)
                    && let Some(h) = hist.as_mut()
                {
                    h.set_result(result)?;
                }
                for label in labels {
                    if seen
                        .insert(label.clone(), ms)
                        .is_some_and(|t| ms - t < 3500)
                    {
                        continue;
                    }
                    let mut e = event(ms, "不明", "画面表示", 0, "", &label);
                    if let Some(n) = ocr::turn(&label) {
                        e["turn"] = json!(n);
                    }
                    events.push(e);
                }
            }
        }
        if let Some(h) = hist.as_mut() {
            if !events.is_empty() {
                h.append(&events)?;
                for e in &events {
                    println!("{} {} {} {}", e["side"], e["action"], e["name"], e["memo"]);
                }
            }
            if count % 300 == 0 {
                println!(
                    "{} frames  {:.1} fps",
                    count,
                    1000. * count as f64 / ms as f64
                );
            }
        } else {
            writeln!(out, "{}", json!({"count":count,"ms":ms,"events":events}))?;
        }
    }
    if let Some(h) = hist.as_mut() {
        h.append(&[event(last, "不明", "ログ", 0, "", "解析終了")])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gradual() {
        let mut a = vec![0; 8];
        assert!(!dirty(&mut a, vec![8; 8]));
        assert!(dirty(&mut a, vec![14; 8]));
    }
    #[test]
    #[ignore = "explicit benchmark"]
    fn timed_catalog() {
        let mut idx = Index::load().unwrap();
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../build/notes-cards.sqlite3");
        let db =
            rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
                .unwrap();
        let mut stmt = db.prepare("select id,png from cards order by id").unwrap();
        let imgs: Vec<_> = stmt
            .query_map([], |row| {
                Ok((row.get::<_, u32>(0)?, row.get::<_, Vec<u8>>(1)?))
            })
            .unwrap()
            .map(|r| {
                let (id, b) = r.unwrap();
                (
                    id,
                    image::load_from_memory(&b)
                        .unwrap()
                        .resize_exact(133, 168, image::imageops::FilterType::CatmullRom)
                        .to_rgba8(),
                )
            })
            .collect();
        let mut times = vec![];
        for i in 0..8 {
            let start = Instant::now();
            let hits: Vec<_> = imgs
                .iter()
                .map(|(_, im)| idx.lookup(im, 532).unwrap().map(|h| (h.0, h.2)))
                .collect();
            let us = start.elapsed().as_micros();
            if i > 0 {
                times.push(us);
            }
            if let Ok(out) = std::env::var("NOTES_BENCH_OUTPUT") {
                if i == 0 {
                    std::fs::write(out, serde_json::to_vec(&hits).unwrap()).unwrap();
                }
            }
            assert_eq!(hits.len(), imgs.len());
            if i == 0 {
                println!(
                    "correct {} rejected {} of {}",
                    imgs.iter()
                        .zip(&hits)
                        .filter(|((id, _), h)| h.is_some_and(|x| x.0 == *id))
                        .count(),
                    hits.iter().filter(|v| v.is_none()).count(),
                    imgs.len()
                );
            }
        }
        times.sort();
        println!("catalog us {times:?}");
    }
    #[test]
    fn new_set_on_two_backgrounds() {
        let mut idx = Index::load().unwrap();
        let db = rusqlite::Connection::open_with_flags(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../build/notes-cards.sqlite3"),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .unwrap();
        let mut stmt = db.prepare("select png from cards where id=?1").unwrap();
        for line in include_str!("../../alpha-set-10011.txt").lines() {
            let id: u32 = line.parse().unwrap();
            let png: Vec<u8> = stmt.query_row([id], |r| r.get(0)).unwrap();
            let original = image::load_from_memory(&png).unwrap().to_rgba8();
            for bg in [[10u32, 14, 20], [230, 220, 210]] {
                let mut flat = original.clone();
                for p in flat.pixels_mut() {
                    let a = p[3] as u32;
                    for c in 0..3 {
                        p[c] = ((p[c] as u32 * a + bg[c] * (255 - a) + 127) / 255) as u8;
                    }
                    p[3] = 255;
                }
                let mut img = image::imageops::resize(
                    &flat,
                    133,
                    168,
                    image::imageops::FilterType::CatmullRom,
                );
                assert_eq!(idx.lookup(&img, 532).unwrap().map(|h| h.0), Some(id));
                if [11144120, 11144122].contains(&id) {
                    for y in 16..28 {
                        for x in 32..104 {
                            img.put_pixel(x, y, image::Rgba([48, 48, 48, 255]));
                        }
                    }
                    assert!(idx.lookup(&img, 532).unwrap().is_none());
                }
            }
        }
    }
    #[test]
    fn native_catalog() {
        let mut index = Index::load().unwrap();
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../build/notes-cards.sqlite3");
        let db =
            rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
                .unwrap();
        let mut stmt = db
            .prepare("select id,png from cards order by id limit 60")
            .unwrap();
        let mut rows = stmt.query([]).unwrap();
        let mut correct = 0;
        while let Some(row) = rows.next().unwrap() {
            let png: Vec<u8> = row.get(1).unwrap();
            let img = image::load_from_memory(&png)
                .unwrap()
                .resize_exact(133, 168, image::imageops::FilterType::CatmullRom)
                .to_rgba8();
            if index
                .lookup(&img, 532)
                .unwrap()
                .is_some_and(|v| v.0 == row.get::<_, u32>(0).unwrap())
            {
                correct += 1;
            }
        }
        assert_eq!(correct, 60);
        assert!(
            index
                .lookup(&vec![0; 133 * 168 * 4], 532)
                .unwrap()
                .is_none()
        );
    }
    #[test]
    fn catalog_repeatability() {
        let mut index = Index::load().unwrap();
        let mut second = Index::load().unwrap();
        let (mut total, mut unknown, mut wrong) = (0, 0, 0);
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../build/notes-cards.sqlite3");
        let db =
            rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
                .unwrap();
        let mut stmt = db.prepare("select id,png from cards order by id").unwrap();
        let mut rows = stmt.query([]).unwrap();
        let mut correct = 0;
        while let Some(row) = rows.next().unwrap() {
            let png: Vec<u8> = row.get(1).unwrap();
            let img = image::load_from_memory(&png)
                .unwrap()
                .resize_exact(133, 168, image::imageops::FilterType::CatmullRom)
                .to_rgba8();
            total += 1;
            let query = matcher::decode(&descriptor(&img, 532));
            assert_eq!(
                matcher::portable(&query, &index.features.rows),
                index.features.closest(&query)
            );
            let output = index.lookup(&img, 532).unwrap();
            assert_eq!(output, second.lookup(&img, 532).unwrap());
            match output {
                Some((id, _, _)) if id == row.get::<_, u32>(0).unwrap() => correct += 1,
                Some(_) => wrong += 1,
                None => unknown += 1,
            }
        }
        println!("catalog {total} correct {correct} rejected {unknown} wrong {wrong}");
        assert_eq!(total, index.cards.len());
        assert!(correct >= 60 && correct * 100 >= total * 99);
        assert!(
            index
                .lookup(&vec![0; 133 * 168 * 4], 532)
                .unwrap()
                .is_none()
        );
    }
    #[test]
    fn same_frames_both_outputs() {
        let base = std::env::temp_dir().join(format!(
            "notes-replay-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../build/notes-cards.sqlite3");
        let db =
            rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
                .unwrap();
        let mut stmt = db
            .prepare("select id,png from cards order by id limit 60")
            .unwrap();
        let cards: Vec<(u32, image::RgbaImage)> = stmt
            .query_map([], |r| {
                let png: Vec<u8> = r.get(1)?;
                Ok((
                    r.get(0)?,
                    image::load_from_memory(&png)
                        .unwrap()
                        .resize_exact(133, 168, image::imageops::FilterType::CatmullRom)
                        .to_rgba8(),
                ))
            })
            .unwrap()
            .map(|v| v.unwrap())
            .collect();
        assert_eq!(cards.len(), 60);
        let mut reference = Vec::new();
        for record in [false, true] {
            let index = Index::load().unwrap();
            let names = index.cards.clone();
            let (tx, rx) = sync_channel(8);
            let mut state = Live::begin(Flags {
                tx,
                index,
                hwnd: 0,
                pid: 0,
                done: Arc::new(AtomicBool::new(false)),
            });
            let dir = base.clone();
            let worker = std::thread::spawn(move || {
                let mut bytes = Vec::new();
                process_to(rx, names, record.then_some(dir), &mut bytes).unwrap();
                bytes
            });
            let blank = image::RgbaImage::new(960, 530);
            for (k, (_, art)) in cards.iter().enumerate() {
                let mut frame = blank.clone();
                image::imageops::replace(&mut frame, art, 775, 59);
                for y in [34, 43, 52] {
                    for x in 35..60 {
                        frame.put_pixel(x, y, image::Rgba([238, 220, 190, 255]));
                    }
                }
                for y in 239..268 {
                    for x in 836..908 {
                        frame.put_pixel(
                            x,
                            y,
                            image::Rgba(if k % 2 == 0 {
                                [255, 0, 0, 255]
                            } else {
                                [0, 0, 255, 255]
                            }),
                        );
                    }
                }
                for j in 0..6 {
                    let ms = k as u64 * 1000 + j * 1000 / 60;
                    state.analyze(&frame, 960, 530, 3840, ms).unwrap();
                }
                state
                    .analyze(&blank, 960, 530, 3840, k as u64 * 1000 + 800)
                    .unwrap();
            }
            drop(state);
            let output = worker.join().unwrap();
            if record {
                let note = saved_note(&base);
                let actual: Vec<_> = note["events"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|v| v["action"] == "プレイ")
                    .cloned()
                    .collect();
                assert_eq!(actual, reference);
                let saved: Vec<_> = actual
                    .iter()
                    .map(|v| {
                        (
                            v["card"].as_u64().unwrap() as u32,
                            v["side"].as_str().unwrap().to_owned(),
                            v["ms"].as_u64().unwrap(),
                        )
                    })
                    .collect();
                assert_eq!(saved.len(), 60);
                for (j, (id, side, ms)) in saved.iter().enumerate() {
                    assert_eq!(*id, cards[j].0);
                    assert_eq!(side, if j % 2 == 0 { "相手" } else { "自分" });
                    assert_eq!(*ms, j as u64 * 1000 + 16);
                }
            } else {
                for line in String::from_utf8(output).unwrap().lines() {
                    let row: Value = serde_json::from_str(line).unwrap();
                    reference.extend(
                        row["events"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .filter(|v| v["action"] == "プレイ")
                            .cloned(),
                    );
                }
                assert_eq!(reference.len(), 60);
            }
        }
    }
}

#[cfg(test)]
fn saved_note(base: &std::path::Path) -> Value {
    let paths: Vec<_> = std::fs::read_dir(base)
        .unwrap()
        .flatten()
        .map(|e| e.path().join("notes.json"))
        .filter(|p| p.is_file())
        .collect();
    assert_eq!(paths.len(), 1);
    serde_json::from_slice(&std::fs::read(&paths[0]).unwrap()).unwrap()
}

#[derive(Default)]
struct Verdict {
    pending: Option<(&'static str, u64)>,
    done: bool,
}
impl Verdict {
    fn read(&mut self, labels: &[String], ms: u64) -> Option<&'static str> {
        if self.done {
            return None;
        }
        let win = labels
            .iter()
            .any(|x| matches!(x.as_str(), "勝利" | "VICTORY" | "WIN"));
        let loss = labels
            .iter()
            .any(|x| matches!(x.as_str(), "敗北" | "DEFEAT" | "LOSE"));
        if win == loss {
            self.pending = None;
            return None;
        }
        let result = if win { "勝利" } else { "敗北" };
        if self
            .pending
            .is_some_and(|(r, t)| r == result && (400..=3500).contains(&ms.saturating_sub(t)))
        {
            self.done = true;
            return Some(result);
        }
        if !self
            .pending
            .is_some_and(|(r, t)| r == result && ms.saturating_sub(t) < 400)
        {
            self.pending = Some((result, ms));
        }
        None
    }
}
#[test]
fn verdict_and_origins() {
    let mut v = Verdict::default();
    assert_eq!(v.read(&["WIN".into(), "敗北".into()], 0), None);
    assert_eq!(v.read(&["DEFEAT".into()], 1000), None);
    assert_eq!(v.read(&["勝利".into()], 2500), None);
    assert_eq!(v.read(&["VICTORY".into()], 4000), Some("勝利"));
    assert_eq!(v.read(&["敗北".into()], 5500), None);
    for (id, a, o) in [
        (90001110, "プレイ", "生成"),
        (10001110, "初手", "デッキ"),
        (10001110, "プレイ", "不明"),
    ] {
        assert_eq!(event(1, "自分", a, id, "", "")["origin"], o);
    }
}

#[cfg(test)]
mod regression;
