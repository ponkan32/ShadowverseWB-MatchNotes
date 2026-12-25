// Coordinates use the same 960 x 530 reference as the turn button.
fn gem(pixels: &[u8], divisor: usize) -> bool {
    let mut green = 0;
    let mut digit = 0;
    for p in pixels.chunks_exact(4) {
        green += usize::from(
            p[1] > 140 && p[1].saturating_sub(p[2]) > 40 && p[1].saturating_sub(p[0]) > 12,
        );
        digit += usize::from(p[0] > 185 && p[1] > 185 && p[2] > 175);
    }
    green * divisor > pixels.len() / 4 && digit * 100 > pixels.len() / 4
}
pub(super) fn thumbnail(get: &impl Fn([usize; 4]) -> Vec<u8>) -> bool {
    (gem(&get([772, 42, 26, 27]), 9) || gem(&get([775, 62, 26, 27]), 9))
        && !flash(&get([834, 220, 76, 64]))
        && get([803, 40, 89, 50])
            .chunks_exact(4)
            .filter(|p| {
                p[0] > 125
                    && p[1] > 78
                    && (p[0].saturating_sub(p[2]) > 36 || (p[2] > 130 && p[0].abs_diff(p[2]) < 30))
            })
            .count()
            > 42
}

fn flash(button: &[u8]) -> bool {
    button
        .chunks_exact(4)
        .filter(|p| p[0] > 145 && p[1] > 185 && p[2] > 205)
        .count()
        * 3
        > button.len() / 4
}

#[test]
fn turn_flash_is_not_a_card() {
    assert!(flash(&[180, 230, 255, 255].repeat(600)));
    assert!(!flash(&[40, 80, 255, 255].repeat(600)));
    assert!(!gem(&[160, 250, 255, 255].repeat(600), 9));
    assert!(!gem(&[255; 2400], 9));
    assert!(!gem(&[80, 220, 10, 255].repeat(600), 9));
}

pub(super) fn center(get: &impl Fn([usize; 4]) -> Vec<u8>) -> bool {
    // A card being drawn is smaller and only clips this area.
    gem(&get([353, 96, 44, 45]), 3)
        && get([403, 105, 160, 34])
            .chunks_exact(4)
            .filter(|p| p[0] > 188 && p[1] > 184 && p[2] > 170)
            .count()
            > 32
}

// Sample the central card at catalog scale, independently of capture resolution.
pub(super) fn art(
    src: &[u8],
    w: usize,
    h: usize,
    pitch: usize,
    index: &mut super::Index,
) -> super::Res<Option<super::Hit>> {
    let mut buf = vec![0; 133 * 134 * 4];
    for (left, top) in [(344, 76), (344, 85), (340, 70)] {
        for row in 38..134 {
            let line = &src[((top + 2 * row + 1) * h / super::REF_H) * pitch..];
            for col in 25..109 {
                let i = (left + 2 * col + 1) * w / super::REF_W * 4;
                let k = (row * 133 + col) * 4;
                buf[k..k + 4].copy_from_slice(&line[i..i + 4]);
            }
        }
        if let Some(hit) = index.lookup(&buf, 532)? {
            return Ok(Some(hit));
        }
    }
    Ok(None)
}

#[derive(Default)]
pub(super) struct Pair(Option<(&'static str, u32, &'static str, u64)>);
impl Pair {
    pub(super) fn confirmed(
        &mut self,
        side: &'static str,
        id: u32,
        action: &'static str,
        ms: u64,
    ) -> Option<u64> {
        let old = self.0.replace((side, id, action, ms));
        old.and_then(|(s, c, a, t)| {
            ((s, c, a) == (side, id, action) && (1..=450).contains(&ms.saturating_sub(t)))
                .then_some(t)
        })
    }
}

#[test]
fn require_two_recent_matching_observations() {
    let mut p = Pair::default();
    assert_eq!(p.confirmed("相手", 1, "進化", 100), None);
    assert_eq!(p.confirmed("自分", 1, "進化", 160), None);
    assert_eq!(p.confirmed("自分", 1, "超進化", 220), None);
    assert_eq!(p.confirmed("自分", 1, "超進化", 900), None);
    assert_eq!(p.confirmed("自分", 1, "超進化", 960), Some(900));
}

#[test]
fn partial_badge_during_draw_is_too_small_for_center() {
    let mut pixels = [40, 200, 10, 255].repeat(20);
    pixels.extend([255; 80 * 4]);
    assert!(!gem(&pixels, 3));
    pixels.extend([40, 200, 10, 255].repeat(70));
    assert!(gem(&pixels, 3));
}
