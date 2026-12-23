//! From the sound file of a video (MP4 with AAC) to the few samples per second that [`super::audio`] compares.
//! Up to 2.1.1 ffmpeg did this. The numbers are the same as its own, because the limits in `audio` were found with them.

use super::audio::SAMPLE_RATE;
use crate::types::Error;
use std::f64::consts::PI;
use symphonia::core::errors::Error as SoundError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::TrackType;
use symphonia::core::io::MediaSourceStream;

/// Others would only come from a damaged file, and the filters for them could need any amount of memory.
const RATES: std::ops::RangeInclusive<u32> = SAMPLE_RATE..=192_000;

/// The parts ("boxes") of an MP4 file that follow each other in `data`: where each begins, its kind and its content.
/// Ends at the first one that is not whole.
fn boxes(data: &[u8]) -> impl Iterator<Item = (usize, &[u8], &[u8])> {
    let mut next = 0;
    std::iter::from_fn(move || {
        let at = next;
        let size = u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?);
        let one = data.get(at..at.checked_add(size as usize)?)?;
        let found = (at, one.get(4..8)?, one.get(8..)?);
        next = at + one.len();
        Some(found)
    })
}

/// Two files that arrived one after the other.
pub(super) fn two_files(mut both: Vec<u8>) -> Option<[Vec<u8>; 2]> {
    let second = boxes(&both).filter(|(_, kind, _)| kind == b"ftyp").nth(1)?.0;
    let second = both.split_off(second);
    Some([both, second])
}

/// How many samples at the start do not belong to the sound, as the file says in its edit list. Symphonia leaves that
/// out. The songs of YouTube Music have one and videos do not: without this they were 36 ms apart, or not found at all.
fn unwanted_at_start(file: &[u8]) -> Option<usize> {
    let inside = |data, kind: &[u8; 4]| boxes(data).find(|(_, k, _)| k == kind).map(|(.., content)| content);
    let list = [b"moov", b"trak", b"edts", b"elst"].into_iter().try_fold(file, inside)?;
    // The version and how many there are, then the length and the start of the first
    let start = match list.first()? {
        0 => i32::from_be_bytes(list.get(12..16)?.try_into().ok()?).into(),
        _ => i64::from_be_bytes(list.get(16..24)?.try_into().ok()?),
    };
    usize::try_from(start).ok()
}

/// Leaves out what is too high for the new rate and takes fewer samples, for sound that arrives in pieces.
struct Resampler {
    /// `down` samples come in for every `up` that go out.
    up: usize,
    down: usize,
    /// One for each place between two samples where a new one can be.
    filters: Vec<Vec<f32>>,
    waiting: Vec<f32>,
    /// Where the filter for the next one begins in `waiting`, counted in parts of `1 / up`.
    at: usize,
    out: Vec<f32>,
}

fn common_divisor(a: usize, b: usize) -> usize {
    if b == 0 { a } else { common_divisor(b, a % b) }
}

impl Resampler {
    /// Zero crossings of the filter on each side.
    const CROSSINGS: f64 = 16.0;
    /// Of the frequencies that the new rate can hold.
    const KEPT: f64 = 0.97;

    fn new(rate: u32) -> Self {
        let common = common_divisor(rate as usize, SAMPLE_RATE as usize);
        let (up, down) = (SAMPLE_RATE as usize / common, rate as usize / common);
        let cutoff = Self::KEPT * (up as f64 / down as f64).min(1.0);
        let half = (Self::CROSSINGS / cutoff).ceil();
        let filter = |place: usize| {
            let weight = |i: usize| {
                let x = i as f64 - (half - 1.0) - place as f64 / up as f64;
                let wave = if x == 0.0 { 1.0 } else { (PI * cutoff * x).sin() / (PI * cutoff * x) };
                wave * (0.5 + 0.5 * (PI * x / half).cos())
            };
            let weights: Vec<f64> = (0..2 * half as usize).map(weight).collect();
            let sum: f64 = weights.iter().sum();
            weights.into_iter().map(|w| (w / sum) as f32).collect()
        };
        Self { up, down, filters: (0..up).map(filter).collect(), waiting: vec![0.0; half as usize - 1], at: 0, out: vec![] }
    }

    fn push(&mut self, samples: impl Iterator<Item = f32>) {
        self.waiting.extend(samples);
        loop {
            let (start, filter) = (self.at / self.up, &self.filters[self.at % self.up]);
            let Some(under) = self.waiting.get(start..start + filter.len()) else { break };
            self.out.push(under.iter().zip(filter).map(|(sample, weight)| sample * weight).sum());
            self.at += self.down;
        }
        let done = (self.at / self.up).min(self.waiting.len());
        self.waiting.drain(..done);
        self.at -= done * self.up;
    }
}

fn failed(err: SoundError) -> Error {
    Error::Failed(format!("sound: {err}"))
}

/// The first `seconds` of the sound at [`SAMPLE_RATE`]. The file comes from strangers.
pub fn decode_sound(file: Vec<u8>, seconds: f64) -> Result<Vec<f32>, Error> {
    let mut unwanted = unwanted_at_start(&file).unwrap_or(0);
    let source = MediaSourceStream::new(Box::new(std::io::Cursor::new(file)), Default::default());
    let mut format = symphonia::default::get_probe().probe(&Hint::new(), source, Default::default(), Default::default()).map_err(failed)?;
    let track = format.default_track(TrackType::Audio).ok_or_else(|| Error::Failed("no sound in the file".into()))?;
    let id = track.id;
    let kind = track.codec_params.as_ref().and_then(|p| p.audio()).ok_or_else(|| Error::Failed("unknown kind of sound".into()))?;
    let mut decoder = symphonia::default::get_codecs().make_audio_decoder(kind, &Default::default()).map_err(failed)?;

    let enough = (seconds * SAMPLE_RATE as f64) as usize;
    let mut resampler: Option<Resampler> = None;
    let mut samples: Vec<f32> = vec![];
    // An error ends it like the end of the file: what came before counts
    while let Ok(Some(packet)) = format.next_packet() {
        if packet.track_id != id {
            continue;
        }
        let sound = match decoder.decode(&packet) {
            Ok(sound) => sound,
            Err(SoundError::DecodeError(_)) => continue,
            Err(err) => return Err(failed(err)),
        };
        let (rate, channels) = (sound.spec().rate(), sound.num_planes().max(1));
        if !RATES.contains(&rate) {
            return Err(Error::Failed(format!("{rate} samples per second")));
        }
        sound.copy_to_vec_interleaved(&mut samples);
        let skipped = unwanted.min(samples.len() / channels);
        unwanted -= skipped;
        // As loud as ffmpeg makes it
        let loudness = 1.0 / (channels as f32).sqrt();
        let resampler = resampler.get_or_insert_with(|| Resampler::new(rate));
        resampler.push(samples[skipped * channels..].chunks_exact(channels).map(|frame| frame.iter().sum::<f32>() * loudness));
        if resampler.out.len() >= enough {
            break;
        }
    }
    let mut out = resampler.map(|r| r.out).unwrap_or_default();
    out.truncate(enough);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 10 seconds of noise, then 40 seconds of other noise, in stereo and in pieces as YouTube has it. Made up, no song.
    const SOUND: &[u8] = include_bytes!("../../tests/fixtures/mv_sound.m4a");

    fn decoded(file: &[u8]) -> Vec<f32> {
        decode_sound(file.to_vec(), 1000.0).unwrap()
    }

    /// `start`: what the edit list says to leave out.
    fn with_start(start: i32) -> Vec<u8> {
        let mut file = SOUND.to_vec();
        let list = file.windows(4).position(|w| w == b"elst").unwrap() + 4;
        file[list + 12..list + 16].copy_from_slice(&start.to_be_bytes());
        file
    }

    #[test]
    fn the_samples_are_those_of_ffmpeg() {
        // ffmpeg -i mv_sound.m4a -ac 1 -ar 4000 -f f32le: 200063 samples, and these from the 30th second on
        let expected = [-0.0149, 0.0446, 0.1461, 0.1856, -0.1371, 0.0031, -0.0369, 0.0127, 0.0505, -0.0975, 0.0189, -0.0876];
        let out = decoded(SOUND);
        assert!((200_063 - 40..=200_063).contains(&out.len()), "{}", out.len());
        for (i, (found, expected)) in out[120_000..].iter().zip(expected).enumerate() {
            assert!((found - expected).abs() < 0.003, "sample {i} is {found}, not {expected}");
        }
    }

    #[test]
    fn what_the_edit_list_leaves_out_is_left_out() {
        let whole = decoded(&with_start(0));
        // Two seconds, which is more than one piece of the decoder
        let shorter = decoded(&with_start(88_200));
        assert_eq!(whole.len() - shorter.len(), 8000);
        for i in [100, 40_000, 150_000] {
            assert!((whole[i + 8000] - shorter[i]).abs() < 1e-4, "sample {i}: {} / {}", whole[i + 8000], shorter[i]);
        }
        assert_eq!(decoded(&with_start(-1)).len(), whole.len(), "an empty edit says nothing about the start");
        assert_eq!(decoded(&with_start(i32::MAX)).len(), 0);
    }

    #[test]
    fn only_as_much_as_wanted_is_decoded() {
        assert_eq!(decode_sound(SOUND.to_vec(), 12.5).unwrap(), decoded(SOUND)[..50_000]);
    }

    #[test]
    fn two_files_in_a_row_are_taken_apart() {
        let [first, second] = two_files([SOUND, &with_start(7)[..]].concat()).unwrap();
        assert!(first == SOUND && second == with_start(7));
        for wrong in [vec![], SOUND.to_vec(), b"ERROR: no video".to_vec(), vec![0; 100], vec![0xff; 100]] {
            assert!(two_files(wrong).is_none());
        }
    }

    #[test]
    fn a_file_that_breaks_off_gives_what_came_before() {
        let part = decoded(&SOUND[..SOUND.len() / 2]);
        assert!((60_000..180_000).contains(&part.len()), "{}", part.len());
        assert_eq!(part[..60_000], decoded(SOUND)[..60_000]);
    }

    #[test]
    fn damaged_files_break_nothing() {
        for nothing in [&b""[..], b"\0", b"<html>403</html>", &SOUND[..40]] {
            assert!(decode_sound(nothing.to_vec(), 10.0).is_err());
        }
        let mut seed = 1u32;
        let mut random = |below: usize| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as usize % below
        };
        for round in 0..300 {
            let mut file = SOUND[..20_000].to_vec();
            // Every other time only the beginning, which says how the rest is to be read
            let reach = if round % 2 == 0 { 700 } else { file.len() };
            for _ in 0..1 + random(12) {
                file[random(reach)] = random(256) as u8;
            }
            let _ = decode_sound(file, 5.0); // may fail, may not panic or go on for ever
        }
    }

    /// How loud a tone of `hertz` is afterwards, when it was 1 before.
    fn loudness(rate: u32, hertz: f64) -> f64 {
        let mut resampler = Resampler::new(rate);
        let tone: Vec<f32> = (0..rate * 2).map(|i| (2.0 * PI * hertz * i as f64 / rate as f64).sin() as f32).collect();
        for piece in tone.chunks(1024) {
            resampler.push(piece.iter().copied());
        }
        assert!((7980..=8000).contains(&resampler.out.len()), "{rate}: {}", resampler.out.len());
        let middle = &resampler.out[2000..6000];
        (middle.iter().map(|s| (*s as f64).powi(2)).sum::<f64>() / middle.len() as f64 * 2.0).sqrt()
    }

    #[test]
    fn high_tones_do_not_come_back_as_low_ones() {
        for rate in [48_000, 44_100, 22_050, 8000] {
            assert!((loudness(rate, 1000.0) - 1.0).abs() < 0.01, "{rate}");
            assert!(loudness(rate, 2300.0) < 0.01, "{rate}: {}", loudness(rate, 2300.0));
            assert!(loudness(rate, 3000.0) < 0.001, "{rate}");
        }
        assert!((loudness(4000, 1000.0) - 1.0).abs() < 0.01);
    }
}
