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
    pub fn rows(&mut self, img: &Image) -> Res<Vec<(&'static str, u32, String, u32)>> {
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
        for &y in &lines {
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
            let cards: Vec<_> = words.iter().filter_map(|s| self.lookup(s)).collect();
            if cards.len() != 1 {
                continue;
            }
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
                results.push((side, cards[0].0, cards[0].1.clone(), nums[0]));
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
