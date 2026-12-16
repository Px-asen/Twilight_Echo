//! Cross-platform parity test copied from the reference project:
//! `apple-like-waves/web/tests/golden-vectors.test.ts`.
//!
//! Every vector is a sequence of 800-sample PCM blocks; the analyzer must
//! reproduce the Swift vDSP golden outputs within 1e-5 absolute error.

use serde::Deserialize;
use twilight_windows::apple_wave::SpectrumAnalyzer;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GoldenStep {
    pcm: Vec<f32>,
    output: Vec<f64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GoldenVectorFile {
    name: String,
    band_count: usize,
    sample_rate: f64,
    dt: f64,
    steps: Vec<GoldenStep>,
}

fn check_golden(source: &str) -> f64 {
    let data: GoldenVectorFile = serde_json::from_str(source).expect("valid golden vector");
    let mut analyzer = SpectrumAnalyzer::new(data.band_count, data.sample_rate);
    let mut max_error = 0.0f64;
    for (step_index, step) in data.steps.iter().enumerate() {
        analyzer.push_samples(&step.pcm);
        let actual = analyzer.step(data.dt);
        assert_eq!(actual.len(), data.band_count);
        assert_eq!(step.output.len(), data.band_count);
        for band in 0..data.band_count {
            let error = (actual[band] - step.output[band]).abs();
            max_error = max_error.max(error);
            assert!(
                error < 1e-5,
                "{} step {} band {}: actual {} expected {} error {}",
                data.name,
                step_index,
                band,
                actual[band],
                step.output[band],
                error
            );
        }
    }
    max_error
}

#[test]
fn matches_reference_golden_vectors() {
    let vectors: [(&str, &str); 6] = [
        (
            "log_chirp_6bands.json",
            include_str!("fixtures/apple_wave/log_chirp_6bands.json"),
        ),
        (
            "log_chirp_36bands.json",
            include_str!("fixtures/apple_wave/log_chirp_36bands.json"),
        ),
        (
            "pink_noise_6bands.json",
            include_str!("fixtures/apple_wave/pink_noise_6bands.json"),
        ),
        (
            "pink_noise_36bands.json",
            include_str!("fixtures/apple_wave/pink_noise_36bands.json"),
        ),
        (
            "short_pulse_6bands.json",
            include_str!("fixtures/apple_wave/short_pulse_6bands.json"),
        ),
        (
            "short_pulse_36bands.json",
            include_str!("fixtures/apple_wave/short_pulse_36bands.json"),
        ),
    ];
    for (filename, source) in vectors {
        let error = check_golden(source);
        println!("[Golden Vector] {filename}: max absolute error = {error:.4e}");
        assert!(error < 1e-5, "{filename}: max absolute error {error}");
    }
}
