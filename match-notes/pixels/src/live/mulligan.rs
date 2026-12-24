use super::*;

const X: [usize; 4] = [137, 290, 443, 596];
type Hand = [Hit; 4];

#[derive(Default)]
pub(super) struct Mulligan {
    visible: bool,
    next: u64,
    pending: Option<[u32; 4]>,
    initial: Option<Hand>,
    selection: Option<u8>,
    confirmed: Option<u8>,
    closed: bool,
    done: bool,
}

pub(super) enum Update {
    Initial(Hand),
    Decision(Hand, u8),
    Final(Hand),
}

impl Mulligan {
    pub fn started(&self) -> bool {
        self.initial.is_some()
    }
    pub fn scan(
        &mut self,
        ms: u64,
        get: &impl Fn([usize; 4]) -> Vec<u8>,
        index: &mut Index,
    ) -> Res<(bool, Option<Update>)> {
        if ms < self.next {
            return Ok((self.visible, None));
        }
        self.visible = false;
        self.next = ms + 50;
        // Locate KEEP using its blue heading and the long gold bottom rule.
        let cyan = |y| {
            get([404, y, 59, 14])
                .chunks_exact(4)
                .filter(|p| p[2].saturating_sub(p[0]) > 65)
                .count()
                > 235
        };
        if !cyan(475) {
            return Ok((false, None));
        }
        let bottom = get([106, 493, 650, 10]);
        let Some(edge) = bottom.chunks_exact(650 * 4).position(|line| {
            line.chunks_exact(4)
                .filter(|p| p[0] > 149 && p[1] > 120 && p[0].saturating_sub(p[2]) > 32)
                .count()
                > 550
        }) else {
            return Ok((false, None));
        };
        self.visible = true;
        if self.done {
            return Ok((true, None));
        }
        let framed = edge >= 5;
        let change = cyan(if framed { 61 } else { 40 });
        if change && self.closed {
            return Ok((true, None));
        }
        if !change && !self.closed && !self.started() {
            return Ok((true, None));
        }
        if !change && !self.closed {
            self.closed = true;
            self.pending = None;
            if let (Some(cards), Some(mask)) = (self.initial.take(), self.confirmed) {
                return Ok((true, Some(Update::Decision(cards, mask))));
            }
        }
        let y = if framed { 301 } else { 294 };
        if change && self.started() {
            // A selected slot is occupied above and empty below. Ignore cards in flight.
            let occupied = |x, y| {
                get([x + 16, y, 99, 116])
                    .chunks_exact(4)
                    .filter(|p| p[..3].iter().any(|v| *v > 145))
                    .count()
                    > 800
            };
            let mut mask = 0;
            for (i, x) in X.iter().copied().enumerate() {
                let top = occupied(x, if framed { 108 } else { 88 });
                let low = occupied(x, y + 19);
                if top == low {
                    return Ok((true, None));
                }
                if top {
                    mask |= 1 << i;
                }
            }
            if self.selection == Some(mask) {
                self.confirmed = Some(mask)
            }
            self.selection = Some(mask);
            return Ok((true, None));
        }
        let mut cards = Vec::with_capacity(4);
        for x in X {
            let art = get([x, y, 133, 168]);
            let Some(hit) = index.lookup(&art, 532)? else {
                self.pending = None;
                return Ok((true, None));
            };
            cards.push(hit);
        }
        let cards: Hand = cards.try_into().unwrap();
        let ids = cards.each_ref().map(|v| v.0);
        if self.pending.replace(ids) != Some(ids) {
            return Ok((true, None));
        }
        if change {
            self.initial = Some(cards.clone());
            self.selection = Some(0);
        } else {
            self.done = true;
        }
        Ok((
            true,
            Some(if change {
                Update::Initial(cards)
            } else {
                Update::Final(cards)
            }),
        ))
    }
}

impl Update {
    pub fn events(self, ms: u64) -> Vec<Value> {
        let (cards, action, mask) = match self {
            Self::Initial(cards) => (cards, "初手", None),
            Self::Decision(cards, mask) => (cards, "", Some(mask)),
            Self::Final(cards) => (cards, "交換後", None),
        };
        cards
            .into_iter()
            .enumerate()
            .map(|(i, (id, name, _))| {
                let label = match mask {
                    Some(m) if m & (1 << i) != 0 => "交換",
                    Some(_) => "キープ",
                    None => action,
                };
                event(ms, "自分", label, id, &name, "")
            })
            .collect()
    }
}

#[test]
fn all_decisions() {
    for mask in 0u8..16 {
        let cards = std::array::from_fn(|i| (i as u32, "同名".to_owned(), 900));
        let events = Update::Decision(cards, mask).events(10);
        assert_eq!(
            events.iter().filter(|e| e["action"] == "交換").count(),
            mask.count_ones() as usize
        );
        for (i, row) in events.iter().enumerate() {
            assert_eq!(row["action"] == "キープ", mask & (1 << i) == 0);
        }
    }
}

#[test]
#[ignore = "local RGBA frame stream and expected opening hands"]
fn opening_replay() {
    let base = std::env::temp_dir().join(format!(
        "notes-opening-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&base).unwrap();
    let index = Index::load().unwrap();
    let names = index.cards.clone();
    let (tx, rx) = sync_channel(8);
    let mut live = Live::begin(Flags {
        tx,
        index,
        hwnd: 0,
        pid: 0,
        done: Arc::new(AtomicBool::new(false)),
    });
    let dest = base.clone();
    let worker =
        std::thread::spawn(move || process_to(rx, names, Some(dest), &mut Vec::new()).unwrap());
    let mut input = std::io::stdin().lock();
    let mut bytes = [0; 12];
    input.read_exact(&mut bytes).unwrap();
    let [w, h, n] =
        [0, 4, 8].map(|i| u32::from_le_bytes(bytes[i..i + 4].try_into().unwrap()) as usize);
    assert!(w <= 4096 && h <= 2160 && w >= 640 && h >= 360);
    let mut buf = vec![0; w * h * 4];
    for _ in 0..n {
        let mut stamp = [0; 8];
        input.read_exact(&mut stamp).unwrap();
        input.read_exact(&mut buf).unwrap();
        live.analyze(&buf, w, h, w * 4, u64::from_le_bytes(stamp))
            .unwrap();
    }
    drop(live);
    worker.join().unwrap();
    let db = rusqlite::Connection::open(base.join("history.sqlite3")).unwrap();
    let (id, first): (String, String) = db
        .query_row("select session,first from sessions", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();
    let note: Value =
        serde_json::from_slice(&std::fs::read(base.join(id).join("notes.json")).unwrap()).unwrap();
    eprintln!(
        "frames={n} first={first} classes={} {}",
        note["mine"], note["opponent"]
    );
    let expected: Value =
        serde_json::from_str(&std::env::var("NOTES_EXPECT_OPENING").unwrap()).unwrap();
    for key in ["初手", "交換", "キープ", "交換後"] {
        let actual = note["events"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|row| row["action"] == key)
            .map(|row| row["name"].clone())
            .collect::<Vec<_>>();
        assert_eq!(json!(actual), expected[key], "{key}");
    }
    if expected["full"] == true {
        assert_eq!(note["mine"], expected["mine"]);
        assert_eq!(note["opponent"], expected["opponent"]);
        assert_eq!(
            note["events"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|e| e["action"] == "ターン開始")
                .count(),
            1
        );
    }
    for row in note["events"].as_array().unwrap() {
        assert_ne!(row["action"], "プレイ");
        if row["action"] == "ターン開始" {
            assert!(row["ms"].as_u64().unwrap() > 24000);
        }
    }
    assert_eq!(note["first"], expected["first"]);
    assert_eq!(note["first"], first);
    drop(db);
    std::fs::remove_dir_all(base).unwrap();
}
