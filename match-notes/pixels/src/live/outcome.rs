//! Result lettering is often larger than Windows OCR handles reliably.
//! Check both the strokes and the spaces between strokes so a flash alone
//! cannot satisfy the WIN test. Coordinates use the 16:9 game viewport.
use super::{Res, ocr};
use windows::Media::Ocr::OcrEngine;

const STROKES: [(usize, usize); 18] = [
    // W
    (329, 229),
    (344, 263),
    (365, 307),
    (374, 240),
    (410, 301),
    (447, 249),
    (431, 284),
    // I
    (506, 231),
    (506, 267),
    (506, 304),
    // N
    (554, 243),
    (554, 292),
    (637, 233),
    (637, 275),
    (637, 303),
    (580, 245),
    (605, 272),
    (627, 295),
];
const GAPS: [(usize, usize); 10] = [
    (357, 233),
    (367, 272),
    (393, 300),
    (414, 263),
    (463, 275),
    (483, 249),
    (530, 247),
    (532, 290),
    (576, 285),
    (614, 246),
];

pub(super) fn detect(src: &[u8], w: usize, h: usize, pitch: usize) -> Option<&'static str> {
    if w == 0 || h == 0 || pitch < w.checked_mul(4)? || src.len() < pitch.checked_mul(h)? {
        return None;
    }
    let rgb = |x: usize, y: usize| {
        let i = ((2 * y + 1) * h / 1080) * pitch + ((2 * x + 1) * w / 1920) * 4;
        [src[i] as i32, src[i + 1] as i32, src[i + 2] as i32]
    };
    let mut bright = 0;
    let mut total = 0;
    for (x, y) in STROKES {
        let [r, g, b] = rgb(x, y);
        bright += i32::from(r > 165 && g > 110 && (r > b + 30 || r.min(g).min(b) > 232));
        total += r + g;
    }
    if bright >= 16 {
        let gaps = GAPS
            .iter()
            .map(|&(x, y)| {
                let [r, g, _] = rgb(x, y);
                r + g
            })
            .sum::<i32>();
        if total / 18 - gaps / 10 > 75 {
            return Some("勝利");
        }
    }
    // Bright neutral text inside a dark notice bar. Let OCR determine who retired.
    let dark = (300..660)
        .step_by(12)
        .filter(|&x| rgb(x, 70)[1] < 92 && rgb(x, 95)[1] < 92)
        .count();
    if dark > 24 {
        let letters = (360..600)
            .step_by(4)
            .filter(|&x| {
                (76..90).step_by(2).any(|y| {
                    let [r, g, b] = rgb(x, y);
                    r.min(g).min(b) > 165 && r.max(g).max(b) - r.min(g).min(b) < 45
                })
            })
            .count();
        if letters >= 14 {
            return Some("候補");
        }
    }
    // A loss must have legible light lettering across the central banner.
    // The colour gate alone never decides the result.
    let mut bands = 0;
    for x in (300..660).step_by(60) {
        let mut light = 0;
        for i in (x..x + 60).step_by(5) {
            for j in (216..326).step_by(7) {
                let [r, g, b] = rgb(i, j);
                light += i32::from(b >= 168 && b >= r && g >= 130);
            }
        }
        if (18..155).contains(&light) {
            bands += 1;
        }
    }
    (bands >= 5).then_some("候補")
}

fn interpret(text: &str) -> Option<&'static str> {
    let key = text.trim_matches(['!', ':', '。']);
    match key {
        "WIN" | "VICTORY" | "勝利" | "対戦相手がリタイアしました" | "相手がリタイアしました" => {
            Some("勝利")
        }
        "LOSE" | "DEFEAT" | "敗北" | "あなたがリタイアしました" => Some("敗北"),
        _ => None,
    }
}

pub(super) fn read(img: &ocr::Image, engine: &OcrEngine) -> Res<Option<&'static str>> {
    let mut result = None;
    for (x, y, w, h, scale) in [(315, 63, 330, 36, 2), (185, 155, 590, 220, 1)] {
        let pixels = img.area(x, y, w, h, scale);
        for line in ocr::read(engine, &pixels, w * scale)? {
            if let Some(label) = interpret(&line) {
                if result.is_some_and(|old| old != label) {
                    return Ok(None);
                }
                result = Some(label);
            }
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn result_needs_contrast_and_all_letters() {
        let mut pixels = vec![255; 960 * 540 * 4];
        assert_eq!(detect(&pixels, 960, 540, 3840), None);
        pixels.fill(0);
        for (x, y) in STROKES {
            let i = (y * 960 + x) * 4;
            pixels[i..i + 4].copy_from_slice(&[240, 212, 105, 255]);
        }
        assert_eq!(detect(&pixels, 960, 540, 3840), Some("勝利"));
        assert_eq!(detect(&pixels[..100], 960, 540, 3840), None);
    }
    #[test]
    fn ambiguous_retirement_is_not_a_win() {
        assert_eq!(interpret("対戦相手がリタイアしました。"), Some("勝利"));
        assert_eq!(interpret("リタイアしました。"), None);
        assert_eq!(interpret("LOSE"), Some("敗北"));
        assert_eq!(interpret("リタイアしますか？"), None);
    }
}
