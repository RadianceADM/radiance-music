//! Which note a sung pitch is tuned to.

use super::key::Scale;

/// The nearest note the scale allows to `sung` (MIDI, fractional); ties go down.
pub fn target_midi(sung: f32, scale: &Scale) -> f32 {
    let notes = match scale {
        Scale::Chromatic => return (sung - 0.5).ceil(),
        Scale::Key(k) => k.notes(),
    };
    let below = sung.floor();
    let mut best = below;
    let mut gap = f32::MAX;
    for d in -6..=7 {
        let m = below + d as f32;
        if notes[(m as i32).rem_euclid(12) as usize] {
            let g = (m - sung).abs();
            if g < gap - 1e-6 {
                best = m;
                gap = g;
            }
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::karaoke::key::Key;

    #[test]
    fn nearest_allowed_note() {
        let c = Scale::Key(Key { root: 0, minor: false });
        assert_eq!(target_midi(60.3, &c), 60.0);
        assert_eq!(target_midi(61.2, &c), 62.0); // C♯ isn't in C major: D is nearer than C
        assert_eq!(target_midi(60.9, &c), 60.0); // C is nearer than D
        assert_eq!(target_midi(70.6, &c), 71.0); // B
        assert_eq!(target_midi(61.4, &Scale::Chromatic), 61.0);
        assert_eq!(target_midi(61.6, &Scale::Chromatic), 62.0);
    }
}
