/// The left-hand enlarged card has a raised, gold (evolve) or violet
/// (super-evolve) crest. Require the cost and both stat badges too:
/// particle effects alone can fill the crest region with the same tint.
pub(super) fn candidate(src: &[u8], w: usize, h: usize, pitch: usize) -> Option<&'static str> {
    let fraction = |[x, y, width, height]: [usize; 4], test: fn(u8, u8, u8) -> bool| {
        let mut hits = 0;
        for row in (y..y + height).step_by(2) {
            let line = &src[((2 * row + 1) * h / (2 * super::REF_H)) * pitch..];
            for col in (x..x + width).step_by(2) {
                let p = &line[((2 * col + 1) * w / (2 * super::REF_W)) * 4..];
                hits += usize::from(test(p[0], p[1], p[2]));
            }
        }
        hits * 100 / (width.div_ceil(2) * height.div_ceil(2))
    };
    if fraction([80, 90, 42, 42], |r, g, b| {
        g > 130 && g.saturating_sub(b) > 20 && g.saturating_sub(r) > 4
    }) < 12
        || fraction([102, 430, 35, 38], |r, _, b| {
            b > 120 && b.saturating_sub(r) > 40
        }) < 14
        || fraction([363, 425, 35, 36], |r, _, b| {
            r > 100 && r.saturating_sub(b) > 35
        }) < 6
    {
        return None;
    }
    let crest = [207, 63, 85, 30];
    if fraction(crest, |r, g, b| {
        b > 130 && b.saturating_sub(g) > 12 && b.saturating_sub(r) > 8
    }) >= 35
    {
        Some("超進化")
    } else if fraction(crest, |r, g, b| {
        r > 140 && g > 80 && r.saturating_sub(b) > 25
    }) >= 20
    {
        Some("進化")
    } else {
        None
    }
}

#[test]
fn crest_requires_badges_and_distinguishes_evolution() {
    let mut frame = vec![0u8; 960 * 530 * 4];
    fn paint(frame: &mut [u8], x: usize, y: usize, w: usize, h: usize, rgb: [u8; 3]) {
        for row in y..y + h {
            for col in x..x + w {
                let offset = (row * 960 + col) * 4;
                frame[offset..offset + 3].copy_from_slice(&rgb);
            }
        }
    }
    let classify = |pixels: &[u8]| candidate(pixels, 960, 530, 3840);
    paint(&mut frame, 207, 63, 85, 30, [210, 160, 70]);
    assert_eq!(classify(&frame), None);
    paint(&mut frame, 80, 90, 42, 42, [50, 210, 100]);
    paint(&mut frame, 102, 430, 35, 38, [30, 130, 200]);
    paint(&mut frame, 363, 425, 35, 36, [200, 55, 33]);
    assert_eq!(classify(&frame), Some("進化"));
    paint(&mut frame, 207, 63, 85, 30, [140, 95, 245]);
    assert_eq!(classify(&frame), Some("超進化"));
    paint(&mut frame, 363, 425, 35, 36, [0, 0, 0]);
    assert_eq!(classify(&frame), None);
}
