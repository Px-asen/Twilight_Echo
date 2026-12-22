/// Symmetric six-stop mask shared by the desktop renderers.
pub fn lyric_viewport_alpha(position: f32) -> f32 {
    let edge = position.min(1. - position).max(0.);
    if edge < 0.06 {
        edge * (0.26 / 0.06)
    } else if edge < 0.18 {
        0.26 + (edge - 0.06) * (0.74 / 0.12)
    } else {
        1.
    }
}

#[cfg(test)]
mod tests {
    use super::lyric_viewport_alpha;

    #[test]
    fn original_six_stops_and_intermediate_coverage_are_symmetric() {
        for (position, alpha) in [(0.,0.),(0.03,0.13),(0.06,0.26),(0.12,0.63),(0.18,1.),(0.5,1.)] {
            assert!((lyric_viewport_alpha(position)-alpha).abs()<1e-5);
            assert!((lyric_viewport_alpha(1.-position)-alpha).abs()<1e-5);
        }
        assert_eq!(lyric_viewport_alpha(-0.1),0.);
        assert_eq!(lyric_viewport_alpha(1.1),0.);
    }
}
