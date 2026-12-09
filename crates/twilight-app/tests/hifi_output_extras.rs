//! Compile the actual retained view without attaching a visible desktop or
//! opening the user's device. UI parity is exercised by the paired desktop tour.
#![cfg(feature = "full")]
#[allow(dead_code)]
#[path = "../src/hifi_profiles.rs"]
mod hifi_profiles;
#[test]
fn closed_output_starts_without_device_claims_or_invitation() {
    let state = hifi_profiles::OutputExtras::new(None, std::sync::Arc::new(|| {})).observed();
    assert_eq!(state["open"], false);
    assert_eq!(state["bridge"]["connected"], false);
    assert!(state["draft"].is_null());
    assert!(state["bridge"].get("uri").is_none());
}
