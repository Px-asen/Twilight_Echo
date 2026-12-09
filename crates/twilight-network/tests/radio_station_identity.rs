//! URL paths remain case-sensitive. Editing a collection is atomic and never starts a connection.
use twilight_network::{RadioService, RadioStationInput};

#[tokio::test]
async fn radio_consent_duplicate_feedback_and_newest_first_survive_a_fresh_reader() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("radio-stations.json");
    let service = RadioService::new(path.clone());
    let station = |allow| {
        serde_json::from_value::<RadioStationInput>(serde_json::json!({
            "name":"同名海岸 FM","url":"http://127.0.0.1:1/Coast","allowInsecureHttp":allow
        }))
        .unwrap()
    };
    assert!(service.add_station(station(false)).await.is_err());
    assert!(!path.exists());
    let first = service.add_station(station(true)).await.unwrap();
    let err = service.add_station(station(true)).await.unwrap_err();
    assert!(err.to_string().contains("已收藏"));
    let playlist = "[playlist]\nFile1=http://127.0.0.1:1/Coast\nTitle1=旧\nFile2=http://127.0.0.1:1/coast\nTitle2=同名海岸 FM\nFile3=file:///not-radio";
    assert!(
        service
            .import_playlist(playlist, None, false)
            .await
            .unwrap()
            .is_empty()
    );
    let second = service
        .import_playlist(playlist, None, true)
        .await
        .unwrap()
        .remove(0);
    assert_ne!(first.id, second.id);
    assert!(
        service
            .import_playlist(playlist, None, true)
            .await
            .unwrap()
            .is_empty()
    );
    let reopened = RadioService::new(path);
    assert_eq!(
        reopened.list_stations().await.unwrap(),
        [second.clone(), first.clone()]
    );
    assert!(reopened.remove_station(&first.id).await.unwrap());
    assert_eq!(service.list_stations().await.unwrap(), [second]);
}
