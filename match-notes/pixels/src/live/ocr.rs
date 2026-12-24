use super::*;
use std::collections::HashMap;
use unicode_normalization::UnicodeNormalization;
use windows::{
    Globalization::Language,
    Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap},
    Media::Ocr::OcrEngine,
    Security::Cryptography::CryptographicBuffer,
    core::HSTRING,
};
fn norm(s: &str) -> String {
    s.nfkc()
        .filter(|c| !c.is_whitespace() && !"・「」『』".contains(*c))
        .collect::<String>()
        .to_uppercase()
}
fn folded(s: &str) -> String {
    s.replace('パ', "バ")
        .replace('ピ', "ビ")
        .replace('プ', "ブ")
        .replace('ペ', "ベ")
        .replace('ポ', "ボ")
}
pub struct Reader {
    engine: OcrEngine,
    names: HashMap<String, Option<(u32, String)>>,
    rows: HashMap<(bool, usize), Vec<u8>>,
    aux: [Vec<u8>; 2],
}
fn read(engine: &OcrEngine, p: &[u8], w: usize) -> Res<Vec<String>> {
    let bytes = CryptographicBuffer::CreateFromByteArray(p)?;
    let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
        &bytes,
        BitmapPixelFormat::Bgra8,
        w as i32,
        (p.len() / 4 / w) as i32,
    )?;
    let answer = engine.RecognizeAsync(&bitmap)?.join()?;
    let mut result = vec![];
    for line in answer.Lines()? {
        result.push(norm(&line.Text()?.to_string()));
    }
    bitmap.Close()?;
    Ok(result)
}
pub struct Image {
    pub data: Vec<u8>,
    pub w: usize,
    pub h: usize,
}
impl Image {
    fn area(&self, x: usize, y: usize, w: usize, h: usize, scale: usize) -> Vec<u8> {
        let mut dest = Vec::with_capacity(w * h * scale * scale * 4);
        for j in y * scale..(y + h) * scale {
            let fy = (((j as f32 + 0.5) * self.h as f32 / (530 * scale) as f32) - 0.5).max(0.);
            let sy = fy as usize;
            let dy = fy - sy as f32;
            for i in x * scale..(x + w) * scale {
                let fx = (((i as f32 + 0.5) * self.w as f32 / (960 * scale) as f32) - 0.5).max(0.);
                let sx = fx as usize;
                let dx = fx - sx as f32;
                let o = (sy * self.w + sx) * 4;
                for c in [2, 1, 0] {
                    let row = |k: usize| {
                        self.data[k + c] as f32 * (1. - dx) + self.data[k + c + 4] as f32 * dx
                    };
                    dest.push((row(o) * (1. - dy) + row(o + self.w * 4) * dy + 0.5) as u8);
                }
                dest.push(255);
            }
        }
        dest
    }
}
fn number(s: &str, plain: bool) -> Option<u32> {
    let s = s.trim_end_matches([':', '、', '。']);
    let v = s
        .strip_prefix(['X', '×'])
        .or(if plain { Some(s) } else { None })?;
    v.parse().ok().filter(|n| (1..=30).contains(n))
}
fn narrow_one(img: &Image, y: usize) -> bool {
    let a = img.area(444, y + 8, 16, 22, 2);
    let (mut l, mut t, mut r, mut b, mut n) = (32, 44, 0, 0, 0);
    for (i, p) in a.as_chunks::<4>().0.iter().enumerate() {
        if p[..3].iter().all(|v| *v > 172) {
            l = l.min(i % 32);
            r = r.max(i % 32);
            t = t.min(i / 32);
            b = b.max(i / 32);
            n += 1;
        }
    }
    (52..=100).contains(&n)
        && (5..=9).contains(&l)
        && (9..=15).contains(&t)
        && (7..=11).contains(&(r + 1 - l))
        && (19..=25).contains(&(b + 1 - t))
}

impl Reader {
    pub fn new(cards: Vec<(u32, String)>) -> Res<Self> {
        let mut names = HashMap::new();
        for card in cards {
            names
                .entry(norm(&card.1))
                .and_modify(|v| *v = None)
                .or_insert(Some(card));
        }
        Ok(Self {
            engine: OcrEngine::TryCreateFromLanguage(&Language::CreateLanguage(&HSTRING::from(
                "ja",
            ))?)?,
            names,
            rows: HashMap::new(),
            aux: Default::default(),
        })
    }
    fn lookup(&self, name: &str) -> Option<(u32, String)> {
        if let Some(value) = self.names.get(name) {
            return value.clone();
        }
        if name.chars().count() < 6 {
            return None;
        }
        let f = folded(name);
        let mut hits = self.names.iter().filter(|(k, _)| folded(k) == f);
        let first = hits.next()?.1.clone();
        if hits.next().is_none() { first } else { None }
    }
    fn parse_play(&self, line: &str) -> Option<(u32, String, &'static str)> {
        let line = line.trim_start_matches(['.', '|', '′']);
        let (name, action) = match line.split_once(':') {
            Some(("結晶" | "結品" | "結日" | "日日" | "糸吉品", name)) => (name, "結晶"),
            Some(_) => return None,
            None => (line, "プレイ"),
        };
        let normalized = name
            .replace("ノし", "ル")
            .replace("丿し", "ル")
            .replace('八', "ハ");
        let (id, name) = self
            .lookup(name)
            .or_else(|| self.lookup(&normalized))
            .or_else(|| {
                // Allow one substituted glyph only for long names with a unique match.
                let key = folded(&normalized).replace('ー', "");
                let len = key.chars().count();
                if len < 7 {
                    return None;
                }
                let mut candidates = self.names.iter().filter(|(n, _)| {
                    n.replace('ー', "").chars().count() == len
                        && folded(n)
                            .replace('ー', "")
                            .chars()
                            .zip(key.chars())
                            .filter(|(a, b)| a != b)
                            .count()
                            <= 1
                });
                let candidate = candidates.next()?.1.clone();
                if candidates.next().is_none() {
                    candidate
                } else {
                    None
                }
            })?;
        Some((id, name, action))
    }
    // The tilted evolution title is about four degrees from horizontal.
    pub fn enlarged(&self, img: &Image) -> Res<Option<(u32, String)>> {
        for (scale, binary, tilted) in [
            (3, false, false),
            (3, false, true),
            (3, true, true),
            (2, true, true),
            (2, true, false),
        ] {
            let orig = img.area(141, 86, 218, 58, scale);
            let w = 218 * scale;
            let mut data = Vec::with_capacity(w * 28 * scale * 4);
            for y in 0..28 * scale {
                for x in 0..w {
                    let offset = if tilted {
                        22 * scale - x * 7 / 100
                    } else {
                        14 * scale
                    };
                    let k = ((y + offset) * w + x) * 4;
                    data.extend_from_slice(&orig[k..k + 4]);
                }
            }
            if binary {
                for p in data.chunks_exact_mut(4) {
                    let v = if p[0] > 210 && p[2] > 225 && p[1] > 220 {
                        0
                    } else {
                        255
                    };
                    p[..3].fill(v);
                }
            }
            let line = read(&self.engine, &data, w)?.concat();
            if let Some(card) = self.lookup(&line) {
                return Ok(Some(card));
            }
            let key = |s: &str| {
                s.replace('八', "ハ")
                    .replace('一', "ー")
                    .replace("フナ", "ファ")
            };
            let query = key(&line);
            let n = query.chars().count();
            if n < 5 {
                continue;
            }
            let mut hits = self.names.iter().filter(|(name, _)| {
                let label = key(name);
                let len = label.chars().count();
                if n == len {
                    return label
                        .chars()
                        .zip(query.chars())
                        .filter(|(a, b)| a != b)
                        .count()
                        <= 1;
                }
                // A flare may obscure a short contiguous run within a long name.
                if n < 10 || len <= n || len > n + 3 {
                    return false;
                }
                let prefix = label
                    .chars()
                    .zip(query.chars())
                    .take_while(|(a, b)| a == b)
                    .count();
                let suffix = label
                    .chars()
                    .rev()
                    .zip(query.chars().rev())
                    .take_while(|(a, b)| a == b)
                    .count();
                prefix >= 2 && suffix >= 4 && prefix + suffix >= n
            });
            if let Some((_, Some(card))) = hits.next()
                && hits.next().is_none()
            {
                return Ok(Some(card.clone()));
            }
        }
        Ok(None)
    }
    pub fn center_crystal(&self, img: &Image) -> Res<Option<(u32, String)>> {
        let text = read(&self.engine, &img.area(404, 126, 177, 25, 3), 531)?.concat();
        let Some((prefix, name)) = text.split_once(':') else {
            return Ok(None);
        };
        if !matches!(
            prefix,
            "結晶" | "結品" | "結日" | "日日" | "糸吉品" | "ト藉品"
        ) {
            return Ok(None);
        }
        Ok(self
            .parse_play(&format!("結晶:{name}"))
            .map(|(id, name, _)| (id, name)))
    }
    pub fn mulligan_order(&self, img: &Image) -> Res<Option<&'static str>> {
        for scale in [3, 2] {
            let line = read(&self.engine, &img.area(829, 463, 74, 31, scale), 74 * scale)?.concat();

            match line.as_str() {
                "先攻" => return Ok(Some("先攻")),
                "後攻" => return Ok(Some("後攻")),
                _ => {}
            }
        }
        Ok(None)
    }
    pub fn log_order(&self, img: &Image) -> Res<Option<&'static str>> {
        let label = |y| -> Res<String> {
            let line = read(&self.engine, &img.area(175, y, 185, 28, 3), 555)?.concat();
            Ok(line.replace("ENENIY", "ENEMY").replace("(I)", "(1)"))
        };
        let first = label(235)?;
        if !first.ends_with("TURN(1)") {
            return Ok(None);
        }
        Ok(match (first.as_str(), label(283)?.as_str()) {
            ("ENEMYTURN(1)", "YOURTURN(1)") => Some("後攻"),
            ("YOURTURN(1)", "ENEMYTURN(1)") => Some("先攻"),
            _ => None,
        })
    }
    fn play_name(
        &self,
        img: &Image,
        y: usize,
        words: &[String],
    ) -> Res<Option<(u32, String, &'static str)>> {
        if let Some(card) = words.first().and_then(|s| self.parse_play(s)) {
            return Ok(Some(card));
        }
        // Exclude the artwork and quantity when the line was split by OCR.
        for scale in [3, 2] {
            let text = read(
                &self.engine,
                &img.area(94, y + 4, 258, 29, scale),
                258 * scale,
            )?
            .concat();
            if let Some(card) = self.parse_play(&text) {
                return Ok(Some(card));
            }
        }
        Ok(None)
    }
    pub fn rows(
        &mut self,
        img: &Image,
    ) -> Res<Vec<(&'static str, u32, String, u32, &'static str)>> {
        let mut results = vec![];
        let blue = |x| {
            img.area(x, 143, 45, 3, 1)
                .as_chunks::<4>()
                .0
                .iter()
                .map(|p| p[0] as i32)
                .sum::<i32>()
                / 135
        };
        let (l, r) = (blue(90), blue(320));
        if l.max(r) <= 135 || (l - r).abs() <= 45 {
            self.rows.clear();
            return Ok(results);
        }
        let mine = l > r;
        let side = if mine { "自分" } else { "相手" };
        let border = img.area(88, 155, 252, 315, 1);
        let lines: Vec<_> = border
            .as_chunks::<{ 252 * 4 }>()
            .0
            .iter()
            .enumerate()
            .filter_map(|(i, line)| {
                let total = line
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .filter(|p| {
                        let d = p[0] as i32 - p[2] as i32;
                        if mine { d > 70 } else { d < -70 }
                    })
                    .count();
                (total > 226).then_some(i + 155)
            })
            .collect();
        self.rows
            .retain(|(m, y), _| *m == mine && lines.contains(y));
        // A clipped top border can still leave the full card label visible.
        let mut starts = lines.clone();
        if let Some(&bottom) = lines.first()
            && (187..=192).contains(&bottom)
            && !lines
                .iter()
                .any(|v| (bottom + 34..=bottom + 39).contains(v))
        {
            starts.insert(0, bottom - 36);
        }
        for &y in &starts {
            if y >= 432
                || lines.contains(&(y - 1))
                || !lines.iter().any(|v| (y + 34..=y + 39).contains(v))
            {
                continue;
            }
            let row = self.rows.entry((mine, y)).or_default();
            if !dirty(row, img.area(89, y + 2, 372, 34, 3)) {
                continue;
            }
            let words = read(&self.engine, row, 1116)?;
            let Some((id, name, action)) = self.play_name(img, y, &words)? else {
                continue;
            };
            let mut nums: Vec<_> = words.iter().filter_map(|s| number(s, false)).collect();
            if nums.is_empty() {
                let gray = img.area(428, y + 2, 33, 34, 3);
                for t in [130, 160] {
                    let binary: Vec<_> = gray
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .flat_map(|p| {
                            let v = if p[..3].iter().any(|x| *x < t) {
                                255
                            } else {
                                0
                            };
                            [v, v, v, 255]
                        })
                        .collect();
                    nums = read(&self.engine, &binary, 99)?
                        .iter()
                        .filter_map(|s| number(s, true))
                        .collect();
                    if !nums.is_empty() {
                        break;
                    }
                }
                if nums.is_empty() && narrow_one(img, y) {
                    nums.push(1)
                }
            }
            if nums.len() == 1 {
                results.push((side, id, name, nums[0], action));
            }
        }
        Ok(results)
    }
    pub fn labels(&mut self, img: &Image) -> Res<Vec<String>> {
        let mut tags = vec![];
        for (k, (x, y, w, h)) in [(240, 130, 480, 265), (790, 185, 160, 130)]
            .into_iter()
            .enumerate()
        {
            if !dirty(&mut self.aux[k], img.area(x, y, w, h, 2)) {
                continue;
            }
            for s in read(&self.engine, &self.aux[k], w * 2)? {
                let key = s.trim_matches(['!', ':', '。']);
                if matches!(
                    key,
                    "YOURTURN"
                        | "ENEMYTURN"
                        | "ターン終了"
                        | "勝利"
                        | "敗北"
                        | "VICTORY"
                        | "DEFEAT"
                        | "先攻"
                        | "後攻"
                        | "相手のターン"
                        | "自分のターン"
                        | "引き直し"
                        | "対戦終了"
                        | "WIN"
                        | "LOSE"
                ) || turn(key).is_some()
                {
                    tags.push(key.to_owned())
                }
            }
        }
        Ok(tags)
    }
}
pub fn turn(s: &str) -> Option<u8> {
    let s = s
        .strip_prefix("TURN")
        .or_else(|| s.strip_prefix("ターン"))?;
    s.trim_end_matches("ターン目")
        .parse()
        .ok()
        .filter(|n| *n < 100)
}

fn class_key(s: &str) -> String {
    // OCR can split ル into two strokes or omit dakuten on bright backgrounds.
    s.replace('工', "エ")
        .replace("丿し", "ル")
        .nfd()
        .filter(|c| !matches!(*c, '゙' | '゚' | '、'))
        .collect()
}
impl Reader {
    pub fn classes(&self, img: &Image) -> Res<Option<[&'static str; 2]>> {
        const NAMES: [&str; 7] = [
            "エルフ",
            "ロイヤル",
            "ウィッチ",
            "ドラゴン",
            "ナイトメア",
            "ビショップ",
            "ネメシス",
        ];
        // Lower-left and lower-right class labels in the 960 x 530 capture space.
        let mut pair = [""; 2];
        for (i, x) in [86, 742].into_iter().enumerate() {
            for scale in [2, 3] {
                let threshold = 210;
                let mut region = img.area(x, 348, 132, 39, scale);
                for pixel in region.chunks_exact_mut(4) {
                    let v = if pixel[..3].iter().all(|v| *v > threshold) {
                        0
                    } else {
                        255
                    };
                    pixel[..3].fill(v);
                }
                let lines = read(&self.engine, &region, 132 * scale)?;

                let Some(name) = NAMES.into_iter().find(|name| {
                    lines
                        .iter()
                        .any(|line| class_key(line).contains(&class_key(name)))
                }) else {
                    continue;
                };
                pair[i] = name;
                break;
            }
            if pair[i].is_empty() {
                return Ok(None);
            }
        }
        Ok(Some(pair))
    }
}

#[test]
#[ignore = "requires a local VS screenshot and Japanese OCR"]
fn vs_screen() {
    let src = image::open(std::env::var_os("NOTES_VS_IMAGE").unwrap())
        .unwrap()
        .to_rgba8();
    let reader = Reader::new(vec![]).unwrap();
    for frame in [
        src.clone(),
        image::imageops::crop_imm(&src, 2, 45, 1920, 1080).to_image(),
    ] {
        let img = Image {
            w: frame.width() as usize,
            h: frame.height() as usize,
            data: frame.into_raw(),
        };
        let order = order::detect(&img.data, img.w, img.h, img.w * 4);
        if order.is_some() {
            let mut same = img.data.clone();
            let (left, right, width) = if order == Some("先攻") {
                (275, 1243, 250)
            } else {
                (639, 1151, 81)
            };
            for line in same.chunks_exact_mut(img.w * 4) {
                line.copy_within(left * 4..(left + width) * 4, right * 4);
            }
            assert_eq!(order::detect(&same, img.w, img.h, img.w * 4), None);
        }
        let expected_order = std::env::var("NOTES_ORDER").unwrap_or("不明".into());
        assert_eq!(order.unwrap_or("不明"), expected_order);
        let expected = std::env::var("NOTES_VS_PAIR").unwrap();
        assert_eq!(
            reader.classes(&img).unwrap().unwrap_or(["", ""]).join(","),
            expected
        );
        let base = std::env::temp_dir().join(format!("vs-{}-{}", std::process::id(), img.w));
        std::fs::create_dir(&base).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        tx.send(Packet {
            count: 1,
            ms: 100,
            hand: None,
            play: None,
            img: Some(img),
            aux: true,
            probe: Default::default(),
            order: None,
        })
        .unwrap();
        tx.send(Packet {
            count: 2,
            ms: 200,
            hand: None,
            play: None,
            img: None,
            aux: false,
            probe: Default::default(),
            order,
        })
        .unwrap();
        drop(tx);
        process_to(rx, vec![], Some(base.clone()), &mut Vec::new()).unwrap();
        let db = rusqlite::Connection::open(base.join("history.sqlite3")).unwrap();
        let (id, mine, opponent): (String, String, String) = db
            .query_row("select session,mine,opponent from sessions", [], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .unwrap();
        assert_eq!(format!("{mine},{opponent}"), expected);
        let note: Value =
            serde_json::from_slice(&std::fs::read(base.join(id).join("notes.json")).unwrap())
                .unwrap();
        assert_eq!(note["first"], expected_order);
        assert_eq!(
            db.query_row("select first from sessions", [], |r| r.get::<_, String>(0))
                .unwrap(),
            expected_order
        );
        assert_eq!(note["mine"], mine);
        assert_eq!(note["opponent"], opponent);
        drop(db);
        std::fs::remove_dir_all(base).unwrap();
    }
}

#[test]
fn play_prefix() {
    let reader = Reader::new(vec![(1, "テストカード".into())]).unwrap();
    for prefix in ["結晶:", "結品:", "日日:"] {
        assert_eq!(
            reader
                .parse_play(&format!("{prefix}テストカード"))
                .unwrap()
                .2,
            "結晶"
        );
    }
    assert_eq!(reader.parse_play("テストカード").unwrap().2, "プレイ");
    assert!(reader.parse_play("別名:テストカード").is_none());
}

#[test]
#[ignore = "requires two local play list screenshots"]
fn play_image() {
    let cases = std::env::var("NOTES_PLAYS").unwrap();
    let mut expected: Vec<(u64, &str)> = serde_json::from_str(&cases).unwrap();
    let crystals = expected
        .iter()
        .filter(|(_, action)| *action == "結晶")
        .count();
    let cards = Index::load().unwrap().cards;
    let provisional = expected
        .iter()
        .find(|(_, action)| *action == "結晶")
        .unwrap()
        .0 as u32;
    let title = cards
        .iter()
        .find(|(id, _)| *id == provisional)
        .unwrap()
        .1
        .clone();
    let base = std::env::temp_dir().join(format!(
        "notes-play-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&base).unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    tx.send(Packet {
        count: 1,
        ms: 100,
        hand: None,
        play: Some(("自分", (provisional, title, 850))),
        img: None,
        aux: false,
        probe: Default::default(),
        order: None,
    })
    .unwrap();
    for (i, key) in [
        "NOTES_PLAY_IMAGE",
        "NOTES_PLAY_MORE",
        "NOTES_PLAY_IMAGE",
        "NOTES_PLAY_MORE",
    ]
    .iter()
    .enumerate()
    {
        let frame = image::open(std::env::var_os(key).unwrap())
            .unwrap()
            .to_rgba8();
        let img = Image {
            w: frame.width() as usize,
            h: frame.height() as usize,
            data: frame.into_raw(),
        };
        tx.send(Packet {
            count: i as u64 + 2,
            ms: 200 + i as u64 * 100,
            hand: None,
            play: None,
            img: Some(img),
            aux: false,
            probe: Default::default(),
            order: None,
        })
        .unwrap();
    }
    drop(tx);
    process_to(rx, cards, Some(base.clone()), &mut Vec::new()).unwrap();
    let db = rusqlite::Connection::open(base.join("history.sqlite3")).unwrap();
    let id: String = db
        .query_row("select session from sessions", [], |r| r.get(0))
        .unwrap();
    let note: Value =
        serde_json::from_slice(&std::fs::read(base.join(id).join("notes.json")).unwrap()).unwrap();
    let mut actual = note["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["side"] == "自分")
        .map(|e| (e["card"].as_u64().unwrap(), e["action"].as_str().unwrap()))
        .collect::<Vec<_>>();
    actual.sort();
    expected.sort();
    assert_eq!(actual, expected);
    assert_eq!(
        db.query_row(
            "select count(*) from events where action='結晶'",
            [],
            |r| r.get::<_, usize>(0)
        )
        .unwrap(),
        crystals
    );
    drop(db);
    std::fs::remove_dir_all(base).unwrap();
}

#[test]
fn count_turns() {
    let mut t = Turns::default();
    for (s, n) in [("相手", 1), ("自分", 1), ("相手", 2), ("自分", 2)] {
        assert!(!t.observe(s, false));
        assert!(t.observe(s, false));
        assert!(!t.observe(s, false));
        assert_eq!(t.number(s), n);
    }
}
#[test]
#[ignore = "local sequence of five game screenshots"]
fn sequence_image() {
    let base = std::env::temp_dir().join(format!(
        "notes-seq-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&base).unwrap();
    let index = Index::load().unwrap();
    let cards = index.cards.clone();
    let (tx, rx) = sync_channel(32);
    let mut state = Live::begin(Flags {
        tx,
        index,
        hwnd: 0,
        pid: 0,
        done: Arc::new(AtomicBool::new(false)),
    });
    for (i, path) in std::env::var("NOTES_SEQUENCE")
        .unwrap()
        .split(';')
        .enumerate()
    {
        let frame = image::open(path).unwrap().to_rgba8();
        for j in 0..3 {
            state
                .analyze(
                    &frame,
                    frame.width() as usize,
                    frame.height() as usize,
                    frame.width() as usize * 4,
                    1000 + i as u64 * 3000 + j * 140,
                )
                .unwrap();
        }
    }
    drop(state);
    process_to(rx, cards, Some(base.clone()), &mut Vec::new()).unwrap();
    let db = rusqlite::Connection::open(base.join("history.sqlite3")).unwrap();
    let id: String = db
        .query_row("select session from sessions", [], |r| r.get(0))
        .unwrap();
    let note: Value =
        serde_json::from_slice(&std::fs::read(base.join(id).join("notes.json")).unwrap()).unwrap();
    eprintln!("{note}");
    let plays = note["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["action"] == "結晶" || e["action"] == "プレイ")
        .collect::<Vec<_>>();
    assert_eq!(plays.len(), 1);
    assert_eq!(plays[0]["action"], "結晶");
    assert_eq!(plays[0]["side"], "自分");
    assert_eq!(plays[0]["turn"], 1);
    assert_eq!(plays[0]["ms"], 7000);
    assert_eq!(plays[0]["memo"], "中央表示");
    assert_eq!(
        plays[0]["card"],
        std::env::var("NOTES_EXPECT_CARD")
            .unwrap()
            .parse::<u32>()
            .unwrap()
    );
    assert_eq!(note["first"], "後攻");
    drop(db);
    std::fs::remove_dir_all(base).unwrap();
}

#[test]
#[ignore = "local animation images"]
fn large_image() {
    let expected = std::env::var("NOTES_EVOS").unwrap();
    for (path, expected) in std::env::var("NOTES_LARGE")
        .unwrap()
        .split(';')
        .zip(expected.split(','))
    {
        let f = image::open(path).unwrap().to_rgba8();
        let index = Index::load().unwrap();
        let cards = index.cards.clone();
        let (tx, rx) = sync_channel(16);
        let mut state = Live::begin(Flags {
            tx,
            index,
            hwnd: 0,
            pid: 0,
            done: Arc::new(AtomicBool::new(false)),
        });
        let preceding = image::open(std::env::var("NOTES_BOARD").unwrap())
            .unwrap()
            .to_rgba8();
        for (i, frame) in [&preceding, &preceding, &f, &f, &f].into_iter().enumerate() {
            state
                .analyze(
                    frame,
                    frame.width() as usize,
                    frame.height() as usize,
                    frame.width() as usize * 4,
                    1000 + i as u64 * 160,
                )
                .unwrap();
        }
        drop(state);
        let mut out = vec![];
        process_to(rx, cards, None, &mut out).unwrap();
        let mut events = vec![];
        for l in String::from_utf8(out).unwrap().lines() {
            let row: Value = serde_json::from_str(l).unwrap();
            events.extend(row["events"].as_array().unwrap().iter().cloned());
        }

        let evolved = events
            .iter()
            .filter(|e| e["action"] == "進化")
            .collect::<Vec<_>>();
        assert_eq!(evolved.len(), 1);
        let (side, id) = expected.split_once(':').unwrap();
        assert_eq!(evolved[0]["side"], side);
        assert_eq!(evolved[0]["card"], id.parse::<u32>().unwrap());
        assert_eq!(evolved[0]["turn"], 1);
    }
}
