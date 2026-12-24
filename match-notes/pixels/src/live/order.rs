// Bright stroke masks for 先 and 後 in a 32-column grid.
const FIRST: [u32; 32] = [
    0, 491520, 34070528, 59236352, 130514944, 132612096, 130514944, 126321536, 260539328,
    252151776, 268435424, 503808000, 470253568, 940015616, 805797888, 1611104272, 1074233400,
    2147975294, 4228350078, 4294967294, 8158208, 7895040, 7886848, 7892992, 7892992, 7892992,
    7892992, 16281600, 15757316, 15757316, 15757316, 31485953,
];
const SECOND: [u32; 32] = [
    0, 6144, 4201472, 6299136, 15744512, 16268352, 33044720, 65024248, 62943480, 252133856,
    241419232, 410117056, 813299584, 2164064096, 15760956, 31464478, 31469599, 65011708, 132120455,
    261094407, 261094402, 461651456, 864057440, 1669363824, 2206236664, 58777848, 58782192,
    58839520, 58842048, 58953664, 59182976, 59117313,
];

fn glyph(src: &[u8], w: usize, h: usize, pitch: usize, x: usize, big: bool) -> Option<bool> {
    // Sample the enlarged reveal and settled cards in the common 960 × 530 space (thousandths of a pixel).
    let (dx, dy, top) = if big {
        (3094, 2353, 176510)
    } else {
        (998, 988, 225932)
    };
    let mut rows = [0u64; 64];
    for (j, row) in rows.iter_mut().enumerate() {
        let y = (top + j * dy) * h / (1000 * super::REF_H);
        for i in 0..40 {
            let col = (x + i * dx) * w / (1000 * super::REF_W);
            let k = y * pitch + col * 4;
            let lit = if big {
                src[k] > 244 && src[k + 1] > 240 && src[k + 2] > 204
            } else {
                src[k] > 218 && src[k + 1] > 207 && src[k + 2] > 168
            };
            *row = (*row << 1) | u64::from(lit);
        }
    }
    let mut scores = [0, 0];
    for window in rows.windows(32) {
        for shift in 0..=8 {
            let mut hits = [0, 0];
            let mut n = 0;
            for (i, r) in window.iter().enumerate() {
                let bits = (r >> shift) as u32;
                n += bits.count_ones();
                hits[0] += (bits & FIRST[i]).count_ones();
                hits[1] += (bits & SECOND[i]).count_ones();
            }
            for (k, mask) in [FIRST, SECOND].iter().enumerate() {
                let total = mask.iter().map(|r| r.count_ones()).sum::<u32>();
                scores[k] = scores[k].max(200 * hits[k] / (n + total));
            }
        }
    }

    if scores[0].max(scores[1]) >= 68 && scores[0].abs_diff(scores[1]) >= 10 {
        Some(scores[0] > scores[1])
    } else {
        None
    }
}

pub fn detect(src: &[u8], w: usize, h: usize, pitch: usize) -> Option<&'static str> {
    for (big, left, right) in [(false, 318836, 574304), (true, 137214, 620208)] {
        if let Some(first) = glyph(src, w, h, pitch, left, big)
            && glyph(src, w, h, pitch, right, big) == Some(!first)
        {
            return Some(if first { "先攻" } else { "後攻" });
        }
    }
    None
}
