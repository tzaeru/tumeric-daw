//! Where a loop's seam crossfade takes its lead-in from.
//!
//! Approaching the loop end, the reader fades in the sound that leads up to the loop's `lead`
//! frame, so the wrap to the loop start lands on matching material. Usually the lead is the loop
//! start itself and the lead-in is what the file plays before it. A loop that starts too close
//! to the beginning of the file has no such sound, so its lead is the point inside the loop
//! whose following sound best matches the sound after the start: a few cycles on for a steady
//! tone, the next similar hit in a drum loop. Found once at load time.

use crate::sample::Frames;

/// How far past the loop start the search looks.
const LEAD_SEARCH_SECONDS: f64 = 1.0;
/// Points per candidate in the coarse pass, which tries every frame...
const COARSE_POINTS: usize = 32;
/// ...and how many of its best candidates the exact pass compares in full.
const SHORTLIST: usize = 8;

/// The lead for a loop over `start..end` whose crossfade is `crossfade` frames long, or `None`
/// when there is not enough sound to find one (a file shorter than two crossfades).
pub fn find_lead(
    frames: &Frames,
    start: usize,
    end: usize,
    crossfade: usize,
    rate: u32,
) -> Option<usize> {
    if start >= crossfade {
        return Some(start);
    }
    // Compare as much sound after each candidate as the crossfade is long.
    let window = crossfade.max(1);
    let first = crossfade.max(start + 1);
    let last = end
        .min(start + (LEAD_SEARCH_SECONDS * rate as f64) as usize)
        .min(frames.len().checked_sub(window)?);
    if first > last {
        return None;
    }
    let difference = |candidate: usize, points: usize| {
        let points = points.min(window);
        (0..points)
            .map(|p| {
                let k = p * window / points;
                // Matching right after the seam matters most.
                let weight = 1.0 - k as f32 / window as f32;
                let (a, b) = (
                    frames.at((candidate + k) as i64),
                    frames.at((start + k) as i64),
                );
                weight * ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2))
            })
            .sum::<f32>()
    };
    let mut coarse: Vec<(f32, usize)> = (first..=last)
        .map(|candidate| (difference(candidate, COARSE_POINTS), candidate))
        .collect();
    let keep = SHORTLIST.min(coarse.len());
    coarse.select_nth_unstable_by(keep - 1, |a, b| a.0.total_cmp(&b.0));
    coarse[..keep]
        .iter()
        .map(|&(_, candidate)| (difference(candidate, window), candidate))
        .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
        .map(|(_, candidate)| candidate)
}
