use std::io::{self, Read};
use twilight_db::search_relevance::{Fields, Query, Signals, score};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut input = String::new();
    io::stdin().read_to_string(&mut input)?;
    let data: serde_json::Value = serde_json::from_str(&input)?;
    if let Some(tracks) = data["dictionary"].as_array() {
        let mut index = twilight_db::search_spelling::Index::default();
        for t in tracks {
            index.add_track(
                t["title"].as_str().unwrap_or(""),
                t["artist"].as_str().unwrap_or(""),
                t["album"].as_str().unwrap_or(""),
            );
        }
        let values = data["queries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|q| {
                let q = q.as_str().unwrap();
                serde_json::json!({"lookup":index.lookup(q),"suggest":index.suggest(q)})
            })
            .collect::<Vec<_>>();
        println!("{}", serde_json::to_string(&values)?);
        return Ok(());
    }
    if let Some(tracks) = data["library"].as_array() {
        use twilight_db::{
            TwilightDb,
            library::{TrackInput, upsert_tracks},
            music_search,
        };
        let db = TwilightDb::open_in_memory()?;
        let input = tracks
            .iter()
            .map(|t| TrackInput {
                id: t["id"].as_str().unwrap().into(),
                title: t["title"].as_str().unwrap().into(),
                artist: t["artist"].as_str().unwrap().into(),
                album: t["album"].as_str().unwrap().into(),
                album_artist: t["albumArtist"].as_str().unwrap_or("").into(),
                album_id: t["albumId"].as_str().map(str::to_owned),
                cover_ref: t["cover"].as_str().map(str::to_owned),
                track_number: t["trackNumber"].as_i64(),
                disc_number: t["discNumber"].as_i64(),
                file_path: t["filePath"].as_str().unwrap().into(),
                source: "local".into(),
                codec: t["format"].as_str().unwrap_or("").into(),
                bits_per_sample: t["bitDepth"].as_i64(),
                is_lossless: t["format"] == "flac"
                    || t["bitDepth"].as_i64().is_some_and(|v| v >= 16),
                is_favorite: t["favorite"] == true,
                play_count: t["playCount"].as_i64().unwrap_or(0),
                last_played_at: t["lastPlayed"].as_i64().unwrap_or(0),
                source_payload_json: Some(t.to_string()),
                ..Default::default()
            })
            .collect::<Vec<_>>();
        upsert_tracks(&db, &input)?;
        let mut versions = serde_json::Map::new();
        for version in data["versions"].as_array().unwrap() {
            versions.insert(
                format!("tracks:versions:{}", version["id"].as_str().unwrap()),
                version.clone(),
            );
        }
        twilight_db::personal::upsert_app_kv_domain(
            &db,
            "core:versions",
            7,
            &serde_json::Value::Object(versions).to_string(),
        )?;
        let mut output = Vec::new();
        for request in data["requests"].as_array().unwrap() {
            if let Some(kind) = request.get("kind") {
                let page = twilight_db::collection_search::page(
                    &db,
                    serde_json::from_value(kind.clone())?,
                    request["query"].as_str().unwrap(),
                    request["offset"].as_u64().unwrap() as usize,
                    request["limit"].as_u64().unwrap() as usize,
                    None,
                )?;
                output.push(serde_json::json!({"items":page.items.iter().map(|i|&i.summary).collect::<Vec<_>>(),"total":page.total}));
                continue;
            }
            let search = if request["localOnly"] == true {
                music_search::local_page
            } else {
                music_search::page
            };
            let page = search(
                &db,
                request["query"].as_str().unwrap(),
                request["offset"].as_u64().unwrap() as usize,
                request["limit"].as_u64().unwrap() as usize,
                None,
            )?;
            output.push(serde_json::json!({"ids":page.items.iter().map(|(t,_)|&t.id).collect::<Vec<_>>(),"total":page.total,"hasMore":page.has_more}));
        }
        println!("{}", serde_json::to_string(&output)?);
        return Ok(());
    }
    if let Some(cases) = data["groups"].as_array() {
        use twilight_db::logical_tracks::{
            RecordingVersion, Variant, Versions, build, recording_hint,
        };
        let mut output = Vec::new();
        for case in cases {
            let versions = Versions::new(serde_json::from_value::<Vec<RecordingVersion>>(
                case["versions"].clone(),
            )?);
            let mut variants = Vec::new();
            let mut identities = Vec::new();
            for item in case["inputs"].as_array().unwrap() {
                let track = item["track"].clone();
                identities.push(serde_json::json!({"sourceKey":twilight_db::playlist_migration::source_key(&track)?,"hint":recording_hint(&track)}));
                variants.push(Variant::new(
                    track,
                    item["source"].as_str(),
                    item["sourceName"].as_str(),
                    item["providerAvailable"].as_bool().unwrap_or(true),
                    item["providerReliability"].as_f64().unwrap_or(1.),
                )?);
            }
            output.push(
                serde_json::json!({"identities":identities,"groups":build(variants,&versions)?}),
            );
        }
        println!("{}", serde_json::to_string(&output)?);
        return Ok(());
    }
    let cases: Vec<serde_json::Value> = serde_json::from_value(data)?;
    let output: Vec<_> = cases.iter().map(|case| {
        let fields = Fields::from_track(&case["track"]);
        let mut query = Query::new(case["query"].as_str().unwrap_or(""));
        query.typo_penalty_factor = case["penalty"].as_f64().unwrap_or(1.);
        let file_name = case["fileName"].as_bool().unwrap_or(true);
        serde_json::json!({"matches":fields.matches(&query,file_name),"score":score(&fields,&query,file_name,&Signals::from_track(&case["track"]))})
    }).collect();
    println!("{}", serde_json::to_string(&output)?);
    Ok(())
}
