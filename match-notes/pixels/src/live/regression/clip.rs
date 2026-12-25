//! Opt-in replay. Decoded frames stay in memory; no private media is copied.
use super::*;
use std::io::Read;
use std::process::{Command, Stdio};

const DECODE: &str = r#"
import cv2, sys, struct
c = cv2.VideoCapture(sys.argv[1]); assert c.isOpened(), 'cannot open clip'
n,w,h = (int(c.get(prop)) for prop in (cv2.CAP_PROP_FRAME_COUNT,cv2.CAP_PROP_FRAME_WIDTH,cv2.CAP_PROP_FRAME_HEIGHT))
f = sys.stdout.buffer; f.write(struct.pack('<III', w,h,n))
for i in range(n):
    ok,bgr = c.read(); assert ok and bgr.shape[:2] == (h,w), i
    f.write(struct.pack('<Q',round(c.get(cv2.CAP_PROP_POS_MSEC))))
    f.write(cv2.cvtColor(bgr, cv2.COLOR_BGR2RGBA).tobytes())
f.flush()
"#;

#[test]
#[ignore = "set NOTES_REPLAY_VIDEO to a local clip; uses OpenCV and Windows Japanese OCR"]
fn local_clip_replay() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let video = std::env::var_os("NOTES_REPLAY_VIDEO").expect("set NOTES_REPLAY_VIDEO");
    let mut child = Command::new(root.join(".venv/Scripts/python.exe"))
        .args(["-c", DECODE])
        .arg(video)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut src = child.stdout.take().unwrap();
    let mut header = [0; 12];
    src.read_exact(&mut header).unwrap();
    let [w, h, n] = std::array::from_fn(|i| {
        u32::from_le_bytes(header[4 * i..4 * i + 4].try_into().unwrap()) as usize
    });
    assert!(w > 0 && h > 0 && n > 0);
    let basedir = root.join("build/clip-replay");
    std::fs::create_dir_all(&basedir).unwrap();
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = basedir.join(format!("run-{}-{unique}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let index = Index::load().unwrap();
    let names = index.cards.clone();
    let (tx, packets) = sync_channel(1);
    let mut live = Live::begin(Flags {
        tx,
        index,
        hwnd: 0,
        pid: 0,
        done: Arc::new(AtomicBool::new(false)),
    });
    let (forward, worker_rx) = sync_channel(8);
    let history = dir.clone();
    let worker = std::thread::spawn(move || {
        let mut stream = Vec::new();
        process_to(worker_rx, names, Some(history.clone()), &mut stream).unwrap();
        std::fs::write(history.join("stream.jsonl"), stream).unwrap();
    });
    let mut csv = std::fs::File::create(dir.join("probes.csv")).unwrap();
    writeln!(csv,"frame,ms,board,menu_peaks,thumbnail_gate,thumbnail_id,raw_center_gate,side,sample_turn,center,gem,artwork,kind,log,play,list_pixels").unwrap();
    let mut rgba = vec![0; w * h * 4];
    let mut prev = None;
    let mut gates = [0usize; 8];
    let step: usize = std::env::var("NOTES_REPLAY_STEP")
        .unwrap_or("1".into())
        .parse()
        .unwrap();
    let phase: usize = std::env::var("NOTES_REPLAY_PHASE")
        .unwrap_or("0".into())
        .parse()
        .unwrap();
    for i in 0..n {
        let mut bytes = [0; 8];
        src.read_exact(&mut bytes).unwrap();
        let ms = u64::from_le_bytes(bytes);
        assert!(prev.is_none_or(|p| ms >= p));
        prev = Some(ms);
        src.read_exact(&mut rgba).unwrap();
        if i % step != phase {
            continue;
        }
        let get = |rect| crop(&rgba, w, h, w * 4, rect);
        live.analyze(&rgba, w, h, w * 4, ms).unwrap();
        let pkt = packets.try_recv().unwrap();
        let q = &pkt.probe;
        let rows: Vec<_> = get([36, 29, 22, 46])
            .chunks_exact(88)
            .map(|r| {
                r.chunks_exact(4)
                    .filter(|p| p[0] > 165 && p[1] > 150 && p[2] > 115)
                    .count()
                    >= 17
            })
            .collect();
        let peaks: Vec<_> = rows
            .windows(2)
            .enumerate()
            .filter_map(|(i, v)| (!v[0] && v[1]).then_some(i.to_string()))
            .collect();
        let thumb = presentation::thumbnail(&get);
        let raw_center = presentation::center(&get);
        for (count, b) in gates.iter_mut().zip([
            live.board,
            thumb,
            raw_center,
            q.side.is_some(),
            q.center,
            q.gem,
            q.artwork.is_some(),
            pkt.play.is_some(),
        ]) {
            *count += usize::from(b);
        }
        writeln!(
            csv,
            "{i},{ms},{},{},{},{},{},{},{},{},{},{},{},{},{},{}",
            live.board,
            peaks.join(";"),
            thumb,
            live.hit.as_ref().map_or(0, |h| h.0),
            raw_center,
            q.side.unwrap_or(""),
            q.sample_turn,
            q.center,
            q.gem,
            q.artwork.as_ref().map_or(0, |h| h.0),
            q.kind.unwrap_or(""),
            q.log,
            pkt.play.as_ref().map_or(0, |v| v.1.0),
            !live.last[5].is_empty()
        )
        .unwrap();
        forward.send(pkt).unwrap();
    }
    assert!(child.wait().unwrap().success());
    drop(forward);
    worker.join().unwrap();
    let note = saved_note(&dir);
    let events = note["events"].as_array().unwrap();
    println!(
        "CLIP {w}x{h} frames={n} last_ms={prev:?} gates[board,thumb,raw_center,side,center,gem,artwork,play]={gates:?} run={}",
        dir.display()
    );
    let mut plays = vec![];
    for e in events {
        println!(
            "CLIP event {} {} {} {} {}",
            e["ms"], e["side"], e["action"], e["card"], e["name"]
        );
        if matches!(e["action"].as_str(), Some("プレイ" | "結晶")) {
            plays.push(format!(
                "{}:{}:{}",
                e["side"].as_str().unwrap(),
                e["action"].as_str().unwrap(),
                e["card"]
            ));
        }
    }
    if let Ok(expected) = std::env::var("NOTES_REPLAY_EXPECT") {
        assert_eq!(plays.join(","), expected, "saved plays (ordered)");
    }
}
