//! Keep four independent accumulators in exactly the original order.
const LEN: usize = 432;
pub type Row = [f32; LEN];
pub fn decode(bytes: &[u8]) -> Row {
    std::array::from_fn(|i| f32::from_le_bytes(bytes[4 * i..4 * i + 4].try_into().unwrap()))
}
#[inline(always)]
fn rank(rows: &[Row], mut score: impl FnMut(&Row) -> f32) -> u32 {
    let (mut best, mut second, mut index) = (0., 0., 0);
    for (i, row) in rows.iter().enumerate() {
        let s = score(row);
        if s > best {
            second = best;
            best = s;
            index = i + 1;
        } else if s > second {
            second = s;
        }
    }
    if best < 0.76 || best - second < 0.08 {
        0
    } else {
        index as u32 | (((best * 1000. + 0.5) as u32) << 16)
    }
}
pub fn portable(q: &Row, rows: &[Row]) -> u32 {
    rank(rows, |r| {
        let mut a = [0f32; 4];
        for (x, y) in q.as_chunks::<4>().0.iter().zip(r.as_chunks::<4>().0) {
            for i in 0..4 {
                a[i] += x[i] * y[i];
            }
        }
        a[0] + a[1] + a[2] + a[3]
    })
}
pub struct Catalog {
    pub rows: Vec<Row>,
    #[cfg(target_arch = "x86_64")]
    blocks: Vec<[f32; 8]>,
}
impl Catalog {
    pub fn new(rows: Vec<Row>) -> Self {
        #[cfg(target_arch = "x86_64")]
        let blocks = if std::arch::is_x86_feature_detected!("avx2") {
            rows.chunks(8)
                .flat_map(|block| {
                    (0..LEN)
                        .map(move |j| std::array::from_fn(|k| block.get(k).map_or(0., |r| r[j])))
                })
                .collect()
        } else {
            vec![]
        };
        Self {
            rows,
            #[cfg(target_arch = "x86_64")]
            blocks,
        }
    }
    pub fn closest(&self, q: &Row) -> u32 {
        #[cfg(target_arch = "x86_64")]
        if !self.blocks.is_empty() {
            return unsafe { self.eight(q) };
        }
        portable(q, &self.rows)
    }
    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2")]
    unsafe fn eight(&self, q: &Row) -> u32 {
        use std::arch::x86_64::*;
        let mut scores = [0.; 4096];
        for (block, out) in self
            .blocks
            .chunks_exact(LEN)
            .zip(scores.chunks_exact_mut(8))
        {
            let mut acc = [_mm256_setzero_ps(); 4];
            for (q4, b4) in q.as_chunks::<4>().0.iter().zip(block.as_chunks::<4>().0) {
                for k in 0..4 {
                    // SAFETY: each column contains eight f32. Each lane scores an independent card.
                    let product = _mm256_mul_ps(_mm256_set1_ps(q4[k]), unsafe {
                        _mm256_loadu_ps(b4[k].as_ptr())
                    });
                    acc[k] = _mm256_add_ps(acc[k], product);
                }
            }
            let sum = _mm256_add_ps(_mm256_add_ps(_mm256_add_ps(acc[0], acc[1]), acc[2]), acc[3]);
            // SAFETY: chunks_exact_mut(8) provides eight writable values.
            unsafe {
                _mm256_storeu_ps(out.as_mut_ptr(), sum);
            }
        }
        let mut iter = scores.iter();
        rank(&self.rows, |_| *iter.next().unwrap())
    }
}
impl Catalog {
    pub fn three(&self, q: &[Row; 3]) -> [u32; 3] {
        #[cfg(target_arch = "x86_64")]
        if !self.blocks.is_empty() {
            // SAFETY: blocks are packed only on AVX2 hosts.
            return unsafe { self.three_avx2(q) };
        }
        q.each_ref().map(|v| portable(v, &self.rows))
    }
    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2")]
    unsafe fn three_avx2(&self, q: &[Row; 3]) -> [u32; 3] {
        use std::arch::x86_64::*;
        let mut scores = [[0f32; 4096]; 3];
        for (i, b) in self.blocks.chunks_exact(LEN).enumerate() {
            let mut a = [[_mm256_setzero_ps(); 4]; 3];
            for (j, v) in b.as_chunks::<4>().0.iter().enumerate() {
                for k in 0..4 {
                    // SAFETY: each packed column contains eight f32 values.
                    let column = unsafe { _mm256_loadu_ps(v[k].as_ptr()) };
                    for r in 0..3 {
                        let prod = _mm256_mul_ps(column, _mm256_set1_ps(q[r][4 * j + k]));
                        a[r][k] = _mm256_add_ps(a[r][k], prod);
                    }
                }
            }
            for (row, [x, y, z, w]) in scores.iter_mut().zip(a) {
                let sum = _mm256_add_ps(_mm256_add_ps(_mm256_add_ps(x, y), z), w);
                // SAFETY: obtain an entire eight-value chunk before storing.
                let output = &mut row.as_chunks_mut::<8>().0[i];
                unsafe { _mm256_storeu_ps(output.as_mut_ptr(), sum) };
            }
        }
        std::array::from_fn(|r| {
            let mut it = scores[r].iter();
            rank(&self.rows, |_| *it.next().unwrap())
        })
    }
}

#[test]
fn simultaneous_offsets_match_single_queries_including_tail() {
    let rows: Vec<_> = (0..19)
        .map(|i| {
            let mut row = [0.0; LEN];
            row[i] = 1.;
            row
        })
        .collect();
    let cat = Catalog::new(rows);
    for i in 0..cat.rows.len() {
        let a = cat.rows[i];
        let b = cat.rows[(i + 1) % cat.rows.len()];
        let tie = std::array::from_fn(|j| 0.8 * (a[j] + b[j]));
        let q = [a, b, tie];
        let result = cat.three(&q);
        assert_eq!(result, q.each_ref().map(|v| cat.closest(v)));
        assert_eq!(result[2], 0);
        assert_eq!(result[0] & 65535, (i + 1) as u32);
    }
}
