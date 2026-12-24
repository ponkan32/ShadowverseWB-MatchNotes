mod live;
use std::io::{self, Read, Write};
use std::time::{Duration, Instant};
use xcap::Window;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const THRESHOLD: u8 = 12;

#[cfg(windows)]
fn is_game_process(pid: u32) -> bool {
    use std::ffi::c_void;
    type Handle = *mut c_void;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> Handle;
        fn QueryFullProcessImageNameW(h: Handle, flags: u32, path: *mut u16, len: *mut u32) -> i32;
        fn CloseHandle(h: Handle) -> i32;
    }
    let mut path = vec![0u16; 32768];
    let mut len = path.len() as u32;
    // SAFETY: request query-only access. The buffer covers len UTF-16 units and
    // the handle is closed after the query, including on failure.
    unsafe {
        let handle = OpenProcess(0x1000, 0, pid);
        if handle.is_null() {
            return false;
        }
        let ok = QueryFullProcessImageNameW(handle, 0, path.as_mut_ptr(), &mut len);
        CloseHandle(handle);
        ok != 0
            && String::from_utf16_lossy(&path[..len as usize])
                .rsplit('\\')
                .next()
                .is_some_and(|s| s.eq_ignore_ascii_case("ShadowverseWB.exe"))
    }
}

#[cfg(not(windows))]
fn is_game_process(_: u32) -> bool {
    false
}

fn validate(window: &Window, pid: u32) -> Result<()> {
    if window.pid()? != pid || window.title()? != "ShadowverseWB" || window.is_minimized()? {
        return Err("game window closed, changed or minimized".into());
    }
    Ok(())
}

fn changed_scalar(a: &[u8], b: &[u8]) -> u32 {
    a.as_chunks::<4>()
        .0
        .iter()
        .zip(b.as_chunks::<4>().0.iter())
        .filter(|(a, b)| (0..3).any(|k| a[k].abs_diff(b[k]) > THRESHOLD))
        .count() as u32
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn changed_avx2(a: &[u8], b: &[u8]) -> u32 {
    use std::arch::x86_64::*;
    let mut changed = 0;
    let limit = _mm256_set1_epi8(THRESHOLD as i8);
    let rgb = _mm256_set1_epi32(0x00ff_ffff);
    let (left, tail_a) = a.as_chunks::<32>();
    let (right, tail_b) = b.as_chunks::<32>();
    for (x, y) in left.iter().zip(right) {
        // SAFETY: both chunks hold exactly 32 bytes. No alignment required.
        let x = unsafe { _mm256_loadu_si256(x.as_ptr().cast()) };
        let y = unsafe { _mm256_loadu_si256(y.as_ptr().cast()) };
        let diff = _mm256_or_si256(_mm256_subs_epu8(x, y), _mm256_subs_epu8(y, x));
        let over = _mm256_and_si256(_mm256_subs_epu8(diff, limit), rgb);
        let same = _mm256_cmpeq_epi32(over, _mm256_setzero_si256());
        changed += 8 - _mm256_movemask_ps(_mm256_castsi256_ps(same)).count_ones();
    }
    changed + changed_scalar(tail_a, tail_b)
}

fn changes(a: &[u8], b: &[u8]) -> u32 {
    assert_eq!(a.len(), b.len());
    #[cfg(target_arch = "x86_64")]
    if is_x86_feature_detected!("avx2") {
        // SAFETY: runtime detection confirms this CPU supports the target feature.
        return unsafe { changed_avx2(a, b) };
    }
    changed_scalar(a, b)
}

fn main() -> Result<()> {
    if let Err(e) = run() {
        let msg = e.to_string();
        if std::env::args().nth(1).as_deref() == Some("--desktop")
            && let Ok(root) = live::root()
        {
            let _ = std::fs::write(root.join("record-error.txt"), &msg);
        }
        if msg.starts_with("NOTES_OCR_JA:") {
            eprintln!("{msg}");
            std::process::exit(42);
        }
        return Err(e);
    }
    Ok(())
}
fn run() -> Result<()> {
    match std::env::args().nth(1).as_deref() {
        Some("--pack-index") => return live::pack_index(),
        Some("--check-layout") => return live::check_layout(),
        Some("--check-install") => return live::verify(),
        _ => {}
    }
    if std::env::args_os().len() == 1 || std::env::args().nth(1).as_deref() == Some("--desktop") {
        let games: Vec<_> = Window::all()?
            .into_iter()
            .filter(|w| {
                w.title().ok().as_deref() == Some("ShadowverseWB")
                    && w.pid().is_ok_and(is_game_process)
            })
            .collect();
        if games.len() != 1 {
            return Err("ShadowverseWB を1つ開いてください".into());
        }
        let w = &games[0];
        validate(w, w.pid()?)?;
        println!("対戦ログ開始　Enter で停止・保存　画像保存なし");
        return live::run(w.id()?, w.pid()?, true);
    }
    let mut args = std::env::args().skip(1);
    let hwnd = args
        .next()
        .ok_or("usage: swb-pixels [HWND --live|--log]")?
        .parse::<u32>()?;
    let mode = args.next();
    if args.next().is_some() || !matches!(mode.as_deref(), Some("--log" | "--live")) {
        return Err("usage: swb-pixels [HWND --live|--log]".into());
    }
    let w = Window::all()?
        .into_iter()
        .find(|w| w.id().ok() == Some(hwnd))
        .ok_or("game not found")?;
    let pid = w.pid()?;
    if !is_game_process(pid) {
        return Err("expected ShadowverseWB.exe".into());
    }
    validate(&w, pid)?;
    live::run(hwnd, pid, mode.as_deref() == Some("--log"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rgba_delta_matches_scalar() {
        for n in 0..257 {
            let a: Vec<_> = (0..4 * n + 1).map(|k| (k * 31 + n * 71) as u8).collect();
            let mut b = a.clone();
            for (i, x) in b.iter_mut().skip(1).enumerate() {
                *x = x.wrapping_add([0, 1, 12, 13, 128, 243, 244, 255][(i / 4 + i % 4 + n) % 8]);
            }
            let (a, b) = (&a[1..], &b[1..]);
            assert_eq!(changes(a, b), changed_scalar(a, b));
            assert_eq!(changes(b, a), changed_scalar(a, b));
            assert_eq!(changes(a, a), 0);
        }
    }

    #[test]
    fn ignores_alpha_and_counts_pixels_once() {
        let mut b = [0; 36];
        b[3] = 255;
        b[4] = 12;
        b[8..11].fill(13);
        b[21] = 255;
        b[34] = 13;
        assert_eq!(changes(&[0; 36], &b), 3);
    }
}
