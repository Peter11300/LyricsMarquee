//! Audio alignment: 256-point FFT, 8-band log-spectral flux, chunk matching and offset regions.
//! Values are stored as f32 where the JavaScript version used Float32Array, everything else is f64.

use crate::types::Region;
use crate::util::{js_round, round_to};

const FFT_SIZE: usize = 256;
pub const SAMPLE_RATE: u32 = 4000;
const HOP_SIZE: usize = 160; // 40ms -> 25 fps
const FPS: f64 = SAMPLE_RATE as f64 / HOP_SIZE as f64;

// 8 log-spaced frequency bands for 4000 Hz / 256 FFT (15.625 Hz/bin)
const FREQ_BANDS: [(usize, usize); 8] = [(4, 7), (7, 11), (11, 17), (17, 26), (26, 40), (40, 62), (62, 92), (92, 127)];
const NUM_BANDS: usize = FREQ_BANDS.len();

/// `frames` rows of `NUM_BANDS` values.
pub struct Features {
    pub data: Vec<f32>,
    pub frames: usize,
}

/// One piece of the song found in the video.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Chunk {
    pub st_start_sec: f64,
    pub offset_sec: f64,
    pub mv_start_sec: f64,
    pub correlation: f64,
    pub z_score: f64,
}

fn fft_mag_sq(re: &mut [f32; FFT_SIZE], im: &mut [f32; FFT_SIZE], twiddles: &[(f64, f64)]) -> [f32; FFT_SIZE / 2] {
    let mut j = 0;
    for i in 1..FFT_SIZE {
        let mut bit = FFT_SIZE >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    for &(wlen_re, wlen_im) in twiddles {
        let half = len >> 1;
        for i in (0..FFT_SIZE).step_by(len) {
            let (mut w_re, mut w_im) = (1.0f64, 0.0f64);
            for j in i..i + half {
                let (u_re, u_im) = (re[j] as f64, im[j] as f64);
                let (h_re, h_im) = (re[j + half] as f64, im[j + half] as f64);
                let v_re = h_re * w_re - h_im * w_im;
                let v_im = h_re * w_im + h_im * w_re;
                re[j] = (u_re + v_re) as f32;
                im[j] = (u_im + v_im) as f32;
                re[j + half] = (u_re - v_re) as f32;
                im[j + half] = (u_im - v_im) as f32;
                let next = w_re * wlen_re - w_im * wlen_im;
                w_im = w_re * wlen_im + w_im * wlen_re;
                w_re = next;
            }
        }
        len <<= 1;
    }
    std::array::from_fn(|k| (re[k] as f64 * re[k] as f64 + im[k] as f64 * im[k] as f64) as f32)
}

/// Log energy of every band for every frame.
fn band_energies(samples: &[f32], n_frames: usize) -> Vec<f32> {
    use std::f64::consts::PI;
    let hann: [f32; FFT_SIZE] = std::array::from_fn(|i| (0.5 * (1.0 - ((2.0 * PI * i as f64) / (FFT_SIZE - 1) as f64).cos())) as f32);
    let twiddles: Vec<(f64, f64)> = (1..=FFT_SIZE.trailing_zeros())
        .map(|stage| (-2.0 * PI) / (1u32 << stage) as f64)
        .map(|angle| (angle.cos(), angle.sin()))
        .collect();
    let mut raw = Vec::with_capacity(n_frames * NUM_BANDS);
    for f in 0..n_frames {
        let start = f * HOP_SIZE;
        let mut re: [f32; FFT_SIZE] = std::array::from_fn(|i| (samples[start + i] as f64 * hann[i] as f64) as f32);
        let mut im = [0.0f32; FFT_SIZE];
        let mag = fft_mag_sq(&mut re, &mut im, &twiddles);
        for (from, to) in FREQ_BANDS {
            let sum: f64 = mag[from..to].iter().fold(0.0, |sum, &m| sum + m as f64);
            raw.push((sum * 100.0).ln_1p() as f32);
        }
    }
    raw
}

/// Zero mean and unit variance for every band.
fn normalize_bands(flux: &mut [f32], frames: usize) {
    let count = frames.max(1) as f64;
    for b in 0..NUM_BANDS {
        let column = || (0..frames).map(|f| f * NUM_BANDS + b);
        let mean = column().fold(0.0, |sum, at| sum + flux[at] as f64) / count;
        let variance = column().fold(0.0, |sum, at| {
            let d = flux[at] as f64 - mean;
            sum + d * d
        });
        let std = (variance / count).sqrt();
        let std = if std == 0.0 || std.is_nan() { 1.0 } else { std };
        for at in column() {
            flux[at] = ((flux[at] as f64 - mean) / std) as f32;
        }
    }
}

/// `pcm` is mono 32-bit float, little endian, at `SAMPLE_RATE`.
pub fn extract_spectral_flux(pcm: &[u8]) -> Features {
    let samples: Vec<f32> = pcm.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
    if samples.len() < FFT_SIZE + HOP_SIZE * 10 {
        return Features { data: Vec::new(), frames: 0 };
    }
    let n_frames = (samples.len() - FFT_SIZE) / HOP_SIZE;
    let raw = band_energies(&samples, n_frames);
    let frames = n_frames.saturating_sub(1);
    let mut data: Vec<f32> = (0..frames * NUM_BANDS).map(|i| raw[i + NUM_BANDS] - raw[i]).collect();
    normalize_bands(&mut data, frames);
    Features { data, frames }
}

/// Finds the lag at which `st_dur_sec` of the song, from `st_start_sec`, matches the video best.
pub fn align_chunk(mv: &Features, st: &Features, st_start_sec: f64, st_dur_sec: f64, min_lag_sec: f64, max_lag_sec: f64) -> Option<Chunk> {
    let s0 = js_round(st_start_sec * FPS).max(0.0) as i64;
    let s1 = (st.frames as i64).min(js_round((st_start_sec + st_dur_sec) * FPS) as i64);
    if s1 - s0 < 150 {
        return None;
    }
    let min_lag = js_round(min_lag_sec * FPS) as i64;
    let max_lag = js_round(max_lag_sec * FPS) as i64;

    let score_at = |lag: i64| -> f64 {
        let a = s0.max(-lag);
        let b = s1.min(mv.frames as i64 - lag);
        let count = b - a;
        if count < 150 {
            return f64::NEG_INFINITY;
        }
        let video = &mv.data[(a + lag) as usize * NUM_BANDS..(b + lag) as usize * NUM_BANDS];
        let song = &st.data[a as usize * NUM_BANDS..b as usize * NUM_BANDS];
        let dot = video.iter().zip(song).fold(0.0f64, |dot, (&m, &s)| dot + m as f64 * s as f64);
        dot / (count as usize * NUM_BANDS) as f64
    };

    let (mut best_lag, mut best) = (0i64, f64::NEG_INFINITY);
    let mut coarse = Vec::new();
    for lag in (min_lag..=max_lag).step_by(2) {
        let score = score_at(lag);
        if score > f64::NEG_INFINITY {
            coarse.push(score);
            if score > best {
                (best_lag, best) = (lag, score);
            }
        }
    }
    if coarse.len() < 10 || best == f64::NEG_INFINITY {
        return None;
    }
    // The end of this search moves along with the best lag, as in the original
    let mut lag = best_lag - 4;
    while lag <= best_lag + 4 {
        let score = score_at(lag);
        if score > best {
            (best_lag, best) = (lag, score);
        }
        lag += 1;
    }

    let mean = coarse.iter().sum::<f64>() / coarse.len() as f64;
    let variance = coarse.iter().fold(0.0, |sum, s| sum + (s - mean) * (s - mean)) / coarse.len() as f64;
    let std = variance.sqrt();
    let std = if std == 0.0 || std.is_nan() { 1e-6 } else { std };
    let offset = best_lag as f64 / FPS;
    Some(Chunk {
        st_start_sec,
        offset_sec: round_to(offset, 2),
        mv_start_sec: round_to(st_start_sec + offset, 2),
        correlation: round_to(best, 3),
        z_score: round_to((best - mean) / std, 2),
    })
}

/// Consecutive chunks that agree on the offset.
#[derive(Clone)]
struct Cluster {
    first_st_start_sec: f64,
    count: usize,
    offset_sum: f64,
    avg_offset: f64,
    max_corr: f64,
    max_z: f64,
}

fn cluster(chunks: &[Chunk]) -> Vec<Cluster> {
    // Keep high-confidence chunks only, chronologically by studio time
    let mut good: Vec<&Chunk> = chunks.iter().filter(|c| c.z_score >= 4.4 && c.correlation >= 0.34).collect();
    good.sort_by(|a, b| a.st_start_sec.total_cmp(&b.st_start_sec));
    let mut clusters: Vec<Cluster> = Vec::new();
    for c in good {
        match clusters.last_mut() {
            Some(last) if (c.offset_sec - last.avg_offset).abs() <= 0.45 => {
                last.count += 1;
                last.offset_sum += c.offset_sec;
                last.avg_offset = last.offset_sum / last.count as f64;
                last.max_corr = last.max_corr.max(c.correlation);
                last.max_z = last.max_z.max(c.z_score);
            }
            _ => clusters.push(Cluster {
                first_st_start_sec: c.st_start_sec,
                count: 1,
                offset_sum: c.offset_sec,
                avg_offset: c.offset_sec,
                max_corr: c.correlation,
                max_z: c.z_score,
            }),
        }
    }
    clusters
}

const SAME_OFFSET_SEC: f64 = 0.6;

/// A video only adds time (intro, story scenes), so offsets may never shrink. The chain of clusters with the most
/// support is kept: one wrong match at the start must not decide the timing of the whole song.
fn best_chain(solid: Vec<Cluster>) -> Vec<Cluster> {
    let mut chains: Vec<(usize, Vec<Cluster>)> = Vec::new();
    for cl in solid {
        // The first of the chains with the most support that may come before this cluster
        let before = chains
            .iter()
            .filter(|(_, c)| c.last().is_some_and(|last| last.avg_offset <= cl.avg_offset + SAME_OFFSET_SEC))
            .fold(None::<&(usize, Vec<Cluster>)>, |best, c| if best.is_some_and(|b| c.0 <= b.0) { best } else { Some(c) });
        let (support, mut clusters) = before.cloned().unwrap_or_default();
        let support = support + cl.count;
        clusters.push(cl);
        chains.push((support, clusters));
    }
    chains.into_iter().reduce(|best, c| if c.0 > best.0 { c } else { best }).map(|(_, c)| c).unwrap_or_default()
}

/// Piecewise-constant offsets of the video, from the chunks that can be trusted.
pub fn build_regions_from_chunks(chunks: &[Chunk]) -> Option<Vec<Region>> {
    // A single chunk counts only when it is a very strong match
    let solid: Vec<Cluster> = cluster(chunks).into_iter().filter(|c| c.count >= 2 || (c.max_z >= 6.5 && c.max_corr >= 0.45)).collect();
    let mut regions: Vec<Region> = Vec::new();
    for cl in best_chain(solid) {
        let offset_sec = round_to(cl.avg_offset, 2);
        match regions.last() {
            None => regions.push(Region { from_mv_sec: 0.0, offset_sec }),
            // Mid-song cut: the new region starts where its first matched piece of the video begins
            Some(prev) if offset_sec - prev.offset_sec > SAME_OFFSET_SEC => {
                let from_mv_sec = round_to(cl.first_st_start_sec + offset_sec, 2).max(0.0);
                regions.push(Region { from_mv_sec, offset_sec });
            }
            Some(_) => {}
        }
    }
    (!regions.is_empty()).then_some(regions)
}
