use super::*;
use serde_json::json;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use wasmtime::{Engine, Instance, Memory, Module, Store, TypedFunc};
use windows_capture::{
    capture::{Context, GraphicsCaptureApiHandler},
    frame::Frame,
    graphics_capture_api::InternalCaptureControl,
    settings::*,
};
type ErrBox = Box<dyn std::error::Error + Send + Sync>;
type Res<T> = std::result::Result<T, ErrBox>;
type Hit = (u32, String, u32);

struct Index {
    store: Store<()>,
    mem: Memory,
    base: usize,
    closest: TypedFunc<i32, i32>,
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

pub fn pack_index() -> Result<()> {
    let dir = std::env::current_exe()?.parent().unwrap().join("../..");
    let source = rusqlite::Connection::open_with_flags(
        dir.join("notes-cards.sqlite3"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )?;
    let mut db = rusqlite::Connection::open(dir.join("notes-index.sqlite3"))?;
    let tx = db.transaction()?;
    tx.execute_batch("DROP TABLE IF EXISTS cards;CREATE TABLE cards(id INTEGER PRIMARY KEY,name TEXT NOT NULL,features BLOB NOT NULL CHECK(length(features)=1728));")?;
    let mut stmt = source.prepare("select name,png from cards where id=?1")?;
    for line in include_str!("../../card_ids.txt").lines() {
        let id: u32 = line.trim().parse()?;
        let (name, png): (String, Vec<u8>) =
            stmt.query_row([id], |r| Ok((r.get(0)?, r.get(1)?)))?;
        let image = image::load_from_memory(&png)?
            .resize_exact(133, 168, image::imageops::FilterType::Triangle)
            .to_rgba8();
        tx.execute(
            "insert into cards values(?1,?2,?3)",
            rusqlite::params![id, name, descriptor(&image, 532)],
        )?;
    }
    tx.commit()?;
    db.execute_batch("vacuum")?;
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
        let engine = Engine::default();
        let module = Module::from_file(&engine, dir.join("matcher.wasm"))?;
        let mut store = Store::new(&engine, ());
        let instance = Instance::new(&mut store, &module, &[])?;
        let mem = instance.get_memory(&mut store, "memory").ok_or("memory")?;
        let base = instance
            .get_typed_func::<(), i32>(&mut store, "base")?
            .call(&mut store, ())? as usize;
        let closest = instance.get_typed_func::<i32, i32>(&mut store, "closest")?;
        let db = rusqlite::Connection::open_with_flags(
            dir.join("../../notes-index.sqlite3"),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )?;
        let mut stmt = db.prepare("select id,name,features from cards order by id")?;
        let mut rows = stmt.query([])?;
        let mut cards = Vec::new();
        while let Some(row) = rows.next()? {
            let features: Vec<u8> = row.get(2)?;
            if features.len() != 1728 {
                return Err("invalid descriptor".into());
            }
            cards.push((row.get(0)?, row.get(1)?));
            if cards.len() > 4096 {
                return Err("too many cards".into());
            }
            mem.write(&mut store, base + cards.len() * 1728, &features)?;
        }
        if cards.is_empty() {
            return Err("empty catalog".into());
        }
        Ok(Self {
            store,
            mem,
            base,
            closest,
            cards,
        })
    }
    fn lookup(&mut self, art: &[u8], stride: usize) -> Res<Option<Hit>> {
        self.mem
            .write(&mut self.store, self.base, &descriptor(art, stride))?;
        let code = self
            .closest
            .call(&mut self.store, self.cards.len() as i32)? as u32;
        if code == 0 {
            return Ok(None);
        }
        let (id, name) = &self.cards[(code & 65535) as usize - 1];
        Ok(Some((*id, name.clone(), code >> 16)))
    }
}

struct Live {
    flags: Flags,
    start: Instant,
    deadline: Instant,
    count: u64,
    next_ocr: u64,
    last: Vec<Vec<u8>>,
    slots: [Option<Hit>; 4],
    hand: bool,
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
fn crop(src: &[u8], width: usize, height: usize, pitch: usize, rect: [usize; 4]) -> Vec<u8> {
    let [x, y, w, h] = rect;
    let mut out = Vec::with_capacity(w * h * 4);
    for j in y..y + h {
        let line = &src[((2 * j + 1) * height / 1060) * pitch..];
        for i in x..x + w {
            let k = ((2 * i + 1) * width / 1920) * 4;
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
        if self.flags.done.load(Ordering::Relaxed) || self.start.elapsed().as_secs() >= 3600 {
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
            next_ocr: 0,
            last: vec![vec![]; 6],
            slots: Default::default(),
            hand: false,
            hit: None,
            pending: None,
            active: None,
            last_seen: 0,
        }
    }
    fn analyze(&mut self, src: &[u8], w: usize, h: usize, pitch: usize, ms: u64) -> Res<()> {
        let get = |rect| crop(src, w, h, pitch, rect);
        self.count += 1;

        let mut hand = None;
        if !self.hand {
            for (k, x) in [139, 292, 445, 598].into_iter().enumerate() {
                if dirty(&mut self.last[k], get([x, 301, 133, 168])) {
                    self.slots[k] = self.flags.index.lookup(&self.last[k], 532)?;
                }
            }
            if self.slots.iter().all(Option::is_some) {
                self.hand = true;
                hand = Some(self.slots.clone());
            }
        }
        if dirty(&mut self.last[4], get([770, 54, 143, 178])) {
            self.hit = None;
            for y in [0, 5, 10] {
                for x in [0, 5, 10] {
                    let candidate = self
                        .flags
                        .index
                        .lookup(&self.last[4][(y * 143 + x) * 4..], 572)?;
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
        let aux = ms >= self.next_ocr;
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
        let list = (blue(&left) - blue(&right)).abs() > 45
            && blue(&left).max(blue(&right)) > 135
            && dirty(&mut self.last[5], get([48, 120, 443, 349]));
        let img = if aux || list {
            let mut data = Vec::with_capacity(w * h * 4);
            for line in src.chunks_exact(pitch).take(h) {
                data.extend_from_slice(&line[..w * 4]);
            }
            Some(ocr::Image { data, w, h })
        } else {
            None
        };
        let packet = Packet {
            count: self.count,
            ms,
            hand,
            play,
            img,
            aux,
        };
        if packet.hand.is_some() || packet.play.is_some() || packet.img.is_some() {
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
fn root() -> Result<std::path::PathBuf> {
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
        DrawBorderSettings::Default,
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
    while !done.load(Ordering::Relaxed) && !capture.is_finished() {
        if let Some(b) = &mut frame {
            b.tick();
        }
        std::thread::sleep(Duration::from_millis(50));
        if check(hwnd, pid).is_err()
            || start.elapsed().as_secs() >= 3600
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
mod ocr;
use serde_json::Value;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
struct Packet {
    count: u64,
    ms: u64,
    hand: Option<[Option<Hit>; 4]>,
    play: Option<(&'static str, Hit)>,
    img: Option<ocr::Image>,
    aux: bool,
}
fn event(ms: u64, side: &str, action: &str, id: u32, name: &str, memo: &str) -> Value {
    json!({"ms":ms,"side":side,"turn":0,"action":action,"card":id,"name":name,"origin":"不明","memo":memo})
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
    let mut last = 0;
    let mut counts = std::collections::HashMap::new();
    let mut seen = std::collections::HashMap::new();
    while let Ok(Packet {
        count,
        ms,
        hand,
        play,
        img,
        aux,
    }) = rx.recv()
    {
        last = ms;
        if let Some(root) = &destination
            && hist.is_none()
        {
            hist = Some(history::History::open(root.clone())?);
            if desktop() {
                std::fs::write(root.join("ready"), std::process::id().to_string())?;
            }
        }
        let mut events = vec![];
        if let Some(hand) = hand {
            for (k, (id, name, score)) in hand.into_iter().flatten().enumerate() {
                events.push(event(
                    ms,
                    "自分",
                    "マリガン",
                    id,
                    &name,
                    &format!("初手 {}枠 類似度 {:.3}", k + 1, score as f32 / 1000.),
                ));
            }
        }
        if let Some((side, (id, name, score))) = play {
            *counts.entry((side, id)).or_insert(0) += 1;
            events.push(event(
                ms,
                side,
                "プレイ",
                id,
                &name,
                &format!("右上の表示から推定 類似度 {:.3}", score as f32 / 1000.),
            ));
        }
        if let Some(img) = img {
            for (side, id, name, total) in reader.rows(&img)? {
                let old = counts.entry((side, id)).or_insert(0);
                while *old < total {
                    *old += 1;
                    events.push(event(
                        ms,
                        side,
                        "プレイ",
                        id,
                        &name,
                        &format!("プレイ一覧 累計{}枚目", *old),
                    ));
                }
            }
            if aux {
                for label in reader.labels(&img)? {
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
    fn wasm_catalog() {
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
                let index = rusqlite::Connection::open(base.join("history.sqlite3")).unwrap();
                let session: String = index
                    .query_row("select session from sessions", [], |r| r.get(0))
                    .unwrap();
                let note: Value = serde_json::from_slice(
                    &std::fs::read(base.join(session).join("notes.json")).unwrap(),
                )
                .unwrap();
                let actual: Vec<_> = note["events"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|v| v["action"] == "プレイ")
                    .cloned()
                    .collect();
                assert_eq!(actual, reference);
                let mut q = index
                    .prepare("select card,side,ms from events where action='プレイ' order by seq")
                    .unwrap();
                let saved: Vec<_> = q
                    .query_map([], |r| {
                        Ok((
                            r.get::<_, u32>(0)?,
                            r.get::<_, String>(1)?,
                            r.get::<_, u64>(2)?,
                        ))
                    })
                    .unwrap()
                    .map(|v| v.unwrap())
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
