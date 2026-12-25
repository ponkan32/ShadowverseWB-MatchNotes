//! Deterministic, offline screen fixtures. No OCR, filesystem or capture device.
use super::*;
use image::{Rgba, RgbaImage, imageops::replace};

fn paint(f: &mut RgbaImage, x: u32, y: u32, w: u32, h: u32, color: [u8; 3]) {
    for j in y..y + h {
        for i in x..x + w {
            f.put_pixel(i, j, Rgba([color[0], color[1], color[2], 255]));
        }
    }
}

fn card(n: u32) -> RgbaImage {
    // Distinct bright RGB regions also exercise the occupied-slot detector.
    let palette = [
        [255, 0, 0],
        [0, 255, 0],
        [0, 0, 255],
        [0, 255, 255],
        [255, 0, 255],
        [255, 255, 0],
    ];
    RgbaImage::from_fn(133, 168, |x, y| {
        let [r, g, b] = palette[((n + u32::from(x > 65 && y > 74)) % 6) as usize];
        Rgba([r, g, b, 255])
    })
}

fn start() -> (Live, Receiver<Packet>) {
    let (tx, rx) = sync_channel(2);
    let index = Index {
        frames: Vec::new(),
        cards: (0..6).map(|n| (n + 1, format!("fixture-{n}"))).collect(),
        features: matcher::Catalog::new(
            (0..6)
                .map(|n| matcher::decode(&descriptor(&card(n), 532)))
                .collect(),
        ),
    };
    (
        Live::begin(Flags {
            tx,
            index,
            hwnd: 0,
            pid: 0,
            done: Arc::new(AtomicBool::new(false)),
        }),
        rx,
    )
}

fn feed((live, rx): &mut (Live, Receiver<Packet>), img: &RgbaImage, ms: u64) -> Packet {
    let (w, h) = img.dimensions();
    live.analyze(img, w as usize, h as usize, w as usize * 4, ms)
        .unwrap();
    rx.try_recv().unwrap()
}

#[test]
fn menu_gates_plays_and_clear_rearms_same_card() {
    for scale in [1, 2] {
        let mut state = start();
        let mut frame = RgbaImage::new(960, 530);
        let scaled = |f: &RgbaImage| {
            image::imageops::resize(
                f,
                960 * scale,
                530 * scale,
                image::imageops::FilterType::Nearest,
            )
        };
        replace(&mut frame, &card(3), 775, 59);
        paint(&mut frame, 836, 239, 72, 29, [255, 0, 0]);
        // A thumbnail needs a cost gem, a digit and the title frame.
        paint(&mut frame, 774, 44, 23, 22, [85, 225, 45]);
        paint(&mut frame, 784, 48, 4, 14, [255; 3]);
        paint(&mut frame, 806, 52, 80, 4, [232, 182, 85]);
        for y in [34, 43] {
            paint(&mut frame, 35, y, 25, 1, [245, 230, 190]);
        }
        for t in [0, 16] {
            assert!(feed(&mut state, &scaled(&frame), t).play.is_none());
        }
        assert!(!state.0.board);
        paint(&mut frame, 35, 52, 25, 1, [245, 230, 190]);
        let play = scaled(&frame);
        for (t, expected) in [(32, false), (48, true), (64, false), (80, false)] {
            let actual = feed(&mut state, &play, t).play;
            assert_eq!(
                actual.map(|(s, h)| (s, h.0)),
                expected.then_some(("相手", 4))
            );
        }
        assert!(
            feed(&mut state, &RgbaImage::new(960 * scale, 530 * scale), 650)
                .play
                .is_none()
        );
        assert!(feed(&mut state, &play, 700).play.is_none());
        assert_eq!(feed(&mut state, &play, 716).play.unwrap().1.0, 4);
        paint(&mut frame, 836, 239, 72, 29, [0, 0, 255]);
        let own = scaled(&frame);
        assert!(feed(&mut state, &own, 732).play.is_none());
        assert_eq!(feed(&mut state, &own, 748).play.unwrap().0, "自分");
    }
}

#[test]
fn turn_button_requires_stable_change() {
    let mut state = start();
    let mut frame = RgbaImage::new(960, 530);
    for y in [34, 43, 52] {
        paint(&mut frame, 35, y, 25, 1, [245, 230, 190]);
    }
    let mut turns = Turns::default();
    let mut seen = Vec::new();
    for (i, mine) in [true, true, true, false, true, false, false, true, true]
        .into_iter()
        .enumerate()
    {
        paint(
            &mut frame,
            840,
            220,
            66,
            55,
            if mine { [0, 0, 255] } else { [255, 0, 0] },
        );
        paint(&mut frame, 850, 225, 15, 4, [255; 3]);
        let p = feed(&mut state, &frame, i as u64 * 140).probe;
        let side = p.side.unwrap();
        if turns.observe(side, p.enlarged || p.center) {
            seen.push((i, side, turns.number(side)));
        }
    }
    assert_eq!(seen, [(1, "自分", 1), (6, "相手", 1), (8, "自分", 2)]);
}

#[test]
fn mulligan_frames_distinguish_changed_and_kept_slots() {
    for framed in [false, true] {
        let mut state = start();
        let mut f = RgbaImage::new(960, 530);
        let (change, edge, low, top) = if framed {
            (61, 499, 301, 108)
        } else {
            (40, 493, 294, 88)
        };
        paint(&mut f, 404, 475, 59, 14, [0, 0, 255]);
        paint(&mut f, 106, edge, 650, 1, [255, 210, 0]);
        paint(&mut f, 404, change, 59, 14, [0, 0, 255]);
        for (n, x) in [137, 290, 443, 596].into_iter().enumerate() {
            replace(&mut f, &card(n as u32), x, low);
        }
        let check = |packet: Packet, ids: [u32; 4], labels: [&str; 4]| {
            let events = packet.hand.unwrap().events(packet.ms);
            assert_eq!(events.len(), 4);
            for (j, e) in events.iter().enumerate() {
                assert_eq!(e["card"], ids[j]);
                assert_eq!(e["action"], labels[j]);
                assert_eq!(e["origin"], "デッキ");
                assert_eq!(e["side"], "自分");
            }
        };
        assert!(feed(&mut state, &f, 0).hand.is_none());
        check(feed(&mut state, &f, 60), [1, 2, 3, 4], ["初手"; 4]);
        for (x, n) in [(137, 0), (443, 2)] {
            paint(&mut f, x, low as u32, 133, 168, [0; 3]);
            replace(&mut f, &card(n), x.into(), top);
        }
        for t in [120, 180] {
            assert!(feed(&mut state, &f, t).hand.is_none());
        }
        paint(&mut f, 404, change, 59, 14, [0; 3]);
        replace(&mut f, &card(4), 137, low);
        replace(&mut f, &card(5), 443, low);
        check(
            feed(&mut state, &f, 240),
            [1, 2, 3, 4],
            ["交換", "キープ", "交換", "キープ"],
        );
        assert!(feed(&mut state, &f, 300).hand.is_none());
        check(feed(&mut state, &f, 360), [5, 2, 6, 4], ["交換後"; 4]);
        assert!(feed(&mut state, &f, 420).hand.is_none());
        assert!(!state.0.board);
    }
}

#[test]
fn packed_matcher_preserves_ids_scores_and_abstentions() {
    let mut seed = 1234567u32;
    for len in [1, 7, 8, 9, 15, 16, 17, 65] {
        let rows = (0..len)
            .map(|_| {
                let mut row: matcher::Row = std::array::from_fn(|_| {
                    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                    (seed >> 8) as f32 / 16777216. - 0.5
                });
                let norm = row.iter().map(|x| x * x).sum::<f32>().sqrt();
                for x in &mut row {
                    *x /= norm;
                }
                row
            })
            .collect();
        let cat = matcher::Catalog::new(rows);
        for (i, r) in cat.rows.iter().enumerate() {
            for scale in [0.7, 0.831, 1.] {
                let q = r.map(|n| n * scale);
                let expected = matcher::portable(&q, &cat.rows);
                assert_eq!(
                    expected & 65535,
                    if scale < 0.76 { 0 } else { i as u32 + 1 }
                );
                assert_eq!(cat.closest(&q), expected);
            }
        }
        let q = cat.rows[0];
        assert_eq!(matcher::Catalog::new(vec![q, q]).closest(&q), 0);
    }
}

#[test]
fn button_flash_blocks_even_a_matching_thumbnail() {
    let mut state = start();
    let mut frame = RgbaImage::new(960, 530);
    for y in [34, 43, 52] {
        paint(&mut frame, 35, y, 25, 1, [245, 230, 190]);
    }
    replace(&mut frame, &card(3), 775, 59);
    paint(&mut frame, 774, 44, 23, 22, [85, 225, 45]);
    paint(&mut frame, 784, 48, 4, 14, [255; 3]);
    paint(&mut frame, 806, 52, 80, 4, [232, 182, 85]);
    paint(&mut frame, 834, 220, 76, 64, [155, 246, 255]);
    for t in [0, 17, 34] {
        assert!(feed(&mut state, &frame, t).play.is_none());
    }
    paint(&mut frame, 834, 220, 76, 64, [0, 0, 255]);
    assert!(feed(&mut state, &frame, 51).play.is_none());
    assert_eq!(feed(&mut state, &frame, 68).play.unwrap().1.0, 4);
}

#[test]
fn frequent_verdict_checks_preserve_first_timestamp() {
    for (label, result) in [("WIN", "勝利"), ("LOSE", "敗北")] {
        let mut v = Verdict::default();
        assert_eq!(v.read(&[label.into()], 0), None);
        assert_eq!(v.read(&[label.into()], 220), None);
        assert_eq!(v.read(&[label.into()], 440), Some(result));
        assert_eq!(v.read(&[label.into()], 660), None);
    }
}
