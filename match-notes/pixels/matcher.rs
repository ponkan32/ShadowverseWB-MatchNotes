#![no_std]
use core::arch::wasm32::*;
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    core::arch::wasm32::unreachable()
}

// Row zero is the query. Remaining rows are normalized RGB descriptors.
const LEN: usize = 432;
static mut ROWS: [[f32; LEN]; 4097] = [[0.; LEN]; 4097];
#[unsafe(no_mangle)]
pub extern "C" fn base() -> usize {
    (&raw mut ROWS) as usize
}

#[unsafe(no_mangle)]
pub extern "C" fn closest(n: usize) -> u32 {
    if n == 0 || n > 4096 {
        return 0;
    }
    let mut best = 0.;
    let mut second = 0.;
    let mut index = 0;
    // The host cannot mutate linear memory during this call. Each load is in its row.
    unsafe {
        let q = (&raw const ROWS).cast::<f32>();
        for row in 1..=n {
            let mut acc = f32x4_splat(0.);
            for k in (0..LEN).step_by(4) {
                acc = f32x4_add(
                    acc,
                    f32x4_mul(
                        v128_load(q.add(k).cast()),
                        v128_load(q.add(row * LEN + k).cast()),
                    ),
                );
            }
            let score = f32x4_extract_lane::<0>(acc)
                + f32x4_extract_lane::<1>(acc)
                + f32x4_extract_lane::<2>(acc)
                + f32x4_extract_lane::<3>(acc);
            if score > best {
                second = best;
                best = score;
                index = row
            } else if score > second {
                second = score;
            }
        }
    }
    if best < 0.76 || best - second < 0.08 {
        0
    } else {
        (index as u32) | (((best * 1000. + 0.5) as u32) << 16)
    }
}
