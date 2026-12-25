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
// Alternate art shares the deck slot of the original card. Restrict OCR
// substitutions to the full title so they cannot affect other cards.
fn is_alternate_eyes_eden(label: &str) -> bool {
    let Some(suffix) = label.strip_prefix("弾哭の執行者") else {
        return false;
    };
    let suffix = suffix.trim_start_matches('、');
    matches!(
        suffix,
        "キルザエル" | "キルザェル" | "キルザ工ル" | "ギルザェル"
    )
}

#[test]
fn alternate_illustration_requires_the_full_title() {
    for title in [
        "弾哭の執行者・キルザエル",
        "弾哭の執行者、キルザェル",
        "弾哭の執行者キルザ工ル",
    ] {
        assert!(is_alternate_eyes_eden(&norm(title)));
    }
    assert!(!is_alternate_eyes_eden("キルザエル"));
    assert!(!is_alternate_eyes_eden("弾哭の執行者"));
}

fn folded(s: &str) -> String {
    s.replace('パ', "バ")
        .replace('ピ', "ビ")
        .replace('プ', "ブ")
        .replace('ペ', "ベ")
        .replace('ポ', "ボ")
}
const UNKNOWN: &str = "不明なカード";
type RowHit = (u32, String, &'static str, u32);

#[derive(Default)]
struct RowCache {
    pixels: Vec<u8>,
    pending: Option<RowHit>,
}

impl RowCache {
    // A matching second frame must be read even if the list is perfectly still.
    fn prepare(&mut self, pixels: Vec<u8>) -> bool {
        if self.pending.is_some() {
            self.pixels = pixels;
            true
        } else {
            dirty(&mut self.pixels, pixels)
        }
    }

    fn confirm(&mut self, hit: Option<RowHit>) -> Option<RowHit> {
        let previous = self.pending.take();
        if previous == hit {
            hit
        } else {
            self.pending = hit;
            None
        }
    }
}

// Only retain a placeholder for a legible card label. The raw label is used
// for in-memory deduplication only, never as a guessed catalog identity.
fn unresolved(label: &str) -> Option<(u32, String, &'static str)> {
    let (key, action) = match label.split_once(':') {
        Some(("結晶" | "結品" | "結日" | "日日" | "糸吉品", name)) => (name, "結晶"),
        Some(_) => return None,
        None => (label, "プレイ"),
    };
    if !(2..=40).contains(&key.chars().count())
        || key
            .chars()
            .filter(|c| matches!(c, 'ぁ'..='ヿ' | '一'..='鿿'))
            .count()
            < 2
    {
        return None;
    }
    Some((0, key.to_owned(), action))
}

pub struct Reader {
    pub(super) engine: OcrEngine,
    names: HashMap<String, Option<(u32, String)>>,
    rows: HashMap<(bool, usize), RowCache>,
    unknown: HashMap<(bool, &'static str), HashMap<String, u32>>,
    aux: [Vec<u8>; 2],
}
pub(super) fn read(engine: &OcrEngine, p: &[u8], w: usize) -> Res<Vec<String>> {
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
    pub(super) fn area(&self, x: usize, y: usize, w: usize, h: usize, scale: usize) -> Vec<u8> {
        if self.w == 0 || self.h == 0 {
            return vec![0; w * h * scale * scale * 4];
        }
        let mut dest = Vec::with_capacity(w * h * scale * scale * 4);
        for j in y * scale..(y + h) * scale {
            let fy = super::axis(j, scale, self.h, super::REF_H).clamp(0., (self.h - 1) as f32);
            let sy = fy as usize;
            let dy = fy - sy as f32;
            let below = if sy + 1 < self.h { self.w * 4 } else { 0 };
            for i in x * scale..(x + w) * scale {
                let fx = super::axis(i, scale, self.w, super::REF_W).clamp(0., (self.w - 1) as f32);
                let sx = fx as usize;
                let dx = fx - sx as f32;
                let right = if sx + 1 < self.w { 4 } else { 0 };
                let o = (sy * self.w + sx) * 4;
                for c in [2, 1, 0] {
                    let row = |k: usize| {
                        self.data[k + c] as f32 * (1. - dx) + self.data[k + c + right] as f32 * dx
                    };
                    dest.push((row(o) * (1. - dy) + row(o + below) * dy + 0.5) as u8);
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
            engine: Language::CreateLanguage(&HSTRING::from("ja"))
                .and_then(|language| OcrEngine::TryCreateFromLanguage(&language))
                .map_err(|err| format!("NOTES_OCR_JA: {err}"))?,
            unknown: HashMap::new(),
            names,
            rows: HashMap::new(),
            aux: Default::default(),
        })
    }
    fn lookup(&self, name: &str) -> Option<(u32, String)> {
        if is_alternate_eyes_eden(name) {
            return self.names.get(&norm("弾哭の変貌・アイズエデン"))?.clone();
        }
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
            .replace("知屯", "知恵")
            .replace('煇', "輝")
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
    // A fragment must identify only one catalog title. Avoid matching a
    // shared prefix on similarly named variants.
    fn fragment(&self, line: &str) -> Option<(u32, String)> {
        let key = |s: &str| {
            s.replace('八', "ハ")
                .replace('一', "ー")
                .replace('ィ', "イ")
        };
        let chars = key(line).chars().collect::<Vec<_>>();
        if chars.len() < 9 {
            return None;
        }
        let parts = chars
            .windows(7)
            .map(|w| w.iter().collect::<String>())
            .collect::<Vec<_>>();
        let mut hits = self.names.iter().filter(|(n, _)| {
            let name = key(n);
            parts.iter().any(|p| name.contains(p))
        });
        let hit = hits.next()?.1.clone();
        if hits.next().is_none() { hit } else { None }
    }
    // The tilted evolution title is about four degrees from horizontal.
    pub fn enlarged(&self, img: &Image) -> Res<Option<(u32, String)>> {
        // Settled title in borderless mode, including gold lettering.
        let title = img.area(134, 98, 222, 31, 3);
        let line = read(&self.engine, &title, 666)?.concat();
        if let Some((id, name, _)) = self.parse_play(&line) {
            return Ok(Some((id, name)));
        }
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
            if let Some(hit) = self.fragment(&line) {
                return Ok(Some(hit));
            }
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
    pub fn central(
        &self,
        img: &Image,
        artwork: Option<super::Hit>,
    ) -> Res<Option<((u32, String, &'static str), bool)>> {
        // Crystallize and normal play share art. Read the title before accepting a match.
        let mut unknown = false;
        for (x, y, w) in [(404, 126, 177), (400, 106, 182)] {
            let text = read(
                &self.engine,
                &img.area(x, y, w, if y == 126 { 25 } else { 27 }, 3),
                w * 3,
            )?
            .concat();
            if let Some((prefix, name)) = text.split_once(':') {
                if matches!(
                    prefix,
                    "結晶" | "結品" | "結日" | "日日" | "糸吉品" | "ト藉品"
                ) {
                    return Ok(self
                        .parse_play(&format!("結晶:{name}"))
                        .or_else(|| artwork.map(|(id, n, _)| (id, n, "結晶")))
                        .or_else(|| unresolved(name).map(|_| (0, UNKNOWN.to_owned(), "結晶")))
                        .map(|hit| (hit, false)));
                }
            } else if y == 106
                && let Some((id, name, score)) = artwork.as_ref()
                && *score >= 950
                && !text.is_empty()
                && (text == norm(name)
                    || (text == norm(name).replace('ィ', "イ") && !self.names.contains_key(&text)))
            {
                // Independent title and art on a settled normal-play frame. Windows OCR
                // can render a small katakana i at full size; never override a catalog title.
                return Ok(Some(((*id, name.clone(), "プレイ"), true)));
            } else if let Some(hit) = self.parse_play(&text) {
                return Ok(Some((hit, false)));
            } else if y == 106 && unresolved(&text).is_some() {
                unknown = true;
            }
        }
        if unknown && artwork.is_none() {
            let line = read(&self.engine, &img.area(399, 102, 184, 32, 2), 368)?.concat();
            if let Some(hit) = self.parse_play(&line) {
                return Ok(Some((hit, false)));
            }
        }
        Ok(artwork
            .map(|(id, name, _)| (id, name, "プレイ"))
            .or_else(|| unknown.then(|| (0, UNKNOWN.to_owned(), "プレイ")))
            .map(|hit| (hit, false)))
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
        let mut unknown = words.first().and_then(|word| unresolved(word));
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
            // Keep explicit crystal evidence even if another crop lost the colon.
            if let Some(candidate) = unresolved(&text)
                && (unknown.is_none() || candidate.2 == "結晶")
            {
                unknown = Some(candidate);
            }
        }
        Ok(unknown)
    }

    pub fn clear_list(&mut self) {
        self.rows.clear();
    }

    // live.rs counts ID 0 cumulatively like any other card. Distinct unknown
    // labels must each contribute once, including after scrolling or reopening.
    fn unknown_total(&mut self, mine: bool, action: &'static str, label: String, n: u32) -> u32 {
        let counts = self.unknown.entry((mine, action)).or_default();
        let count = counts.entry(label).or_default();
        *count = (*count).max(n);
        counts.values().sum()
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
        starts.retain(|&y| {
            y < 432
                && !lines.contains(&(y - 1))
                && lines.iter().any(|v| (y + 34..=y + 39).contains(v))
        });
        self.rows
            .retain(|(m, y), _| *m == mine && starts.contains(y));
        for y in starts {
            let row = self.rows.entry((mine, y)).or_default();
            if !row.prepare(img.area(89, y + 2, 372, 34, 3)) {
                continue;
            }
            let words = read(&self.engine, &row.pixels, 1116)?;
            let card = self.play_name(img, y, &words)?;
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
            let hit = match (card, nums.as_slice()) {
                (Some((id, name, action)), [n]) => Some((id, name, action, *n)),
                _ => None,
            };
            if let Some((id, name, action, n)) =
                self.rows.entry((mine, y)).or_default().confirm(hit)
            {
                if id == 0 {
                    let total = self.unknown_total(mine, action, name, n);
                    results.push((side, 0, UNKNOWN.to_owned(), total, action));
                } else {
                    results.push((side, id, name, n, action));
                }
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
            let region = img.area(x, y, w, h, 2);
            if k == 0 {
                // Static result banners need a second independent OCR pass.
                self.aux[k] = region;
            } else if !dirty(&mut self.aux[k], region) {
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
        .replace("知屯", "知恵")
        .replace('煇', "輝")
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
            for (scale, threshold) in [(2, 210), (3, 210), (3, 180), (4, 155)] {
                if threshold < 210 && img.w > 1280 {
                    break;
                }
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

#[cfg(test)]
fn saved_note(base: &std::path::Path) -> Value {
    let paths: Vec<_> = std::fs::read_dir(base)
        .unwrap()
        .map(|item| item.unwrap().path().join("notes.json"))
        .filter(|p| p.is_file())
        .collect();
    assert_eq!(paths.len(), 1);
    serde_json::from_slice(&std::fs::read(&paths[0]).unwrap()).unwrap()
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
        let note = saved_note(&base);
        let (mine, opponent) = expected.split_once(',').unwrap();
        assert_eq!(note["first"], expected_order);
        assert_eq!(note["mine"], mine);
        assert_eq!(note["opponent"], opponent);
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
        "NOTES_PLAY_IMAGE",
        "NOTES_PLAY_MORE",
        "NOTES_PLAY_MORE",
        "NOTES_PLAY_IMAGE",
        "NOTES_PLAY_IMAGE",
        "NOTES_PLAY_MORE",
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
    let note = saved_note(&base);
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
        note["events"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| e["action"] == "結晶")
            .count(),
        crystals
    );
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
    let note = saved_note(&base);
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

#[test]
fn list_needs_two_matches_before_idle() {
    let mut row = RowCache::default();
    let pixels = vec![50; 16];
    let hit = |n| Some((13, "テスト".to_owned(), "プレイ", n));
    assert!(row.prepare(pixels.clone()));
    assert_eq!(row.confirm(hit(20)), None);
    assert!(row.prepare(pixels.clone()));
    assert_eq!(row.confirm(hit(2)), None);
    assert!(row.prepare(pixels.clone()));
    assert_eq!(row.confirm(hit(2)), hit(2));
    assert!(!row.prepare(pixels));
    assert!(row.prepare(vec![100; 16]));
    assert_eq!(row.confirm(hit(3)), None);
    assert_eq!(row.confirm(None), None);
    assert_eq!(row.confirm(hit(3)), None);
    assert_eq!(
        row.confirm(Some((13, "テスト".to_owned(), "結晶", 3))),
        None
    );
}

#[test]
fn ambiguous_card_does_not_pick_an_arbitrary_id() {
    let label = "ストームブラスト";
    let mut reader = Reader::new(vec![(10131320, label.into()), (10831310, label.into())]).unwrap();
    assert_eq!(reader.parse_play(label), None);
    assert_eq!(unresolved("×3"), None);
    assert_eq!(
        unresolved("結晶:新カード"),
        Some((0, "新カード".to_owned(), "結晶"))
    );
    assert_eq!(reader.unknown_total(true, "プレイ", label.into(), 2), 2);
    reader.clear_list();
    assert_eq!(reader.unknown_total(true, "プレイ", label.into(), 1), 2);
    assert_eq!(
        reader.unknown_total(true, "プレイ", "新カード".into(), 1),
        3
    );
    assert_eq!(reader.unknown_total(false, "プレイ", label.into(), 1), 1);
}

#[test]
#[ignore = "requires the supplied five-row play list and Japanese OCR"]
fn unregistered_list_image() {
    let frame = image::open(std::env::var_os("NOTES_PLAY_IMAGE").unwrap())
        .unwrap()
        .to_rgba8();
    let img = Image {
        w: frame.width() as usize,
        h: frame.height() as usize,
        data: frame.into_raw(),
    };
    let mut reader = Reader::new(vec![]).unwrap();
    assert!(reader.rows(&img).unwrap().is_empty());
    reader.clear_list();
    assert!(reader.rows(&img).unwrap().is_empty());
    let rows = reader.rows(&img).unwrap();
    assert_eq!(rows.len(), 5, "{rows:?}");
    assert!(
        rows.iter()
            .all(|(side, id, name, _, _)| *side == "自分" && *id == 0 && name == UNKNOWN)
    );
    for (action, total) in [("結晶", 2), ("プレイ", 3)] {
        assert_eq!(
            rows.iter()
                .filter(|row| row.4 == action)
                .map(|row| row.3)
                .max(),
            Some(total)
        );
    }
    assert!(reader.rows(&img).unwrap().is_empty());
}

impl Reader {
    // Only public log entries naming one unambiguous card are evidence of a draw.
    fn drawn(&self, text: &str) -> Option<(u32, String)> {
        let s = text.trim_end_matches(['。', '!']);
        let name = ["を引いた", "を1枚引いた", "をドローした"]
            .iter()
            .find_map(|suffix| s.strip_suffix(suffix))?;
        self.names
            .get(name.trim_matches(['『', '』', '「', '」']))?
            .clone()
    }
    pub fn public_draws(&self, img: &Image) -> Res<Vec<(&'static str, u32, String)>> {
        let mut draws = vec![];
        let borders = img.area(90, 115, 220, 355, 1);
        let sides: Vec<_> = borders
            .chunks_exact(220 * 4)
            .map(|line| {
                // OCR buffer is BGRA. Log rows have blue (mine) or red (opponent) rails.
                let mut blue = 0;
                let mut red = 0;
                for p in line.chunks_exact(4) {
                    if p[0] > 120 && p[0].saturating_sub(p[2]) > 60 {
                        blue += 1;
                    }
                    if p[2] > 120 && p[2].saturating_sub(p[0]) > 60 {
                        red += 1;
                    }
                }
                if blue > 190 {
                    Some("自分")
                } else if red > 190 {
                    Some("相手")
                } else {
                    None
                }
            })
            .collect();
        for (i, side) in sides.iter().copied().enumerate() {
            let Some(side) = side else { continue };
            if i > 0 && sides[i - 1].is_some()
                || !(35..=41).any(|d| sides.get(i + d) == Some(&Some(side)))
            {
                continue;
            }
            let words = read(&self.engine, &img.area(79, 118 + i, 355, 30, 3), 1065)?;
            for word in words {
                if let Some((id, name)) = self.drawn(&word) {
                    draws.push((side, id, name));
                }
            }
        }
        Ok(draws)
    }
}
#[test]
fn explicit_draw_only() {
    let reader = Reader::new(vec![
        (1, "カード".into()),
        (2, "同名".into()),
        (3, "同名".into()),
    ])
    .unwrap();
    assert_eq!(reader.drawn("カードを引いた").unwrap().0, 1);
    assert_eq!(reader.drawn("カードをドローした").unwrap().0, 1);
    for s in [
        "同名を引いた",
        "カードをプレイした",
        "カードを手札に加えた",
        "1枚引いた",
    ] {
        assert!(reader.drawn(s).is_none());
    }
}
#[test]
#[ignore = "local OCR banner and log fixtures"]
fn outcome_and_draw_image() {
    let mut reader = Reader::new(vec![(10001110, "不屈のファイター".into())]).unwrap();
    for (file, outcome) in [("win", "勝利"), ("loss", "敗北")] {
        let f = image::open(
            std::path::PathBuf::from(std::env::var_os("NOTES_LABELS").unwrap())
                .join(format!("{file}.png")),
        )
        .unwrap()
        .into_rgba8();
        let img = Image {
            w: f.width() as usize,
            h: f.height() as usize,
            data: f.into_raw(),
        };
        let mut v = Verdict::default();
        let labels = reader.labels(&img).unwrap();
        assert_eq!(v.read(&labels, 0), None);
        assert_eq!(
            v.read(&reader.labels(&img).unwrap(), 1500),
            Some(outcome),
            "{labels:?}"
        );
        assert_eq!(
            reader.public_draws(&img).unwrap(),
            vec![("相手", 10001110, "不屈のファイター".into())]
        );
    }
}
