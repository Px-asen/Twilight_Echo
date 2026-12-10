//! A provider may return less credit metadata from a playlist than from Search.
//! Never erase known IDs on a later play of the same source recording, or copy
//! them between different recordings aggregated under one listening-stat key.
use serde_json::Value;

fn usable_id(value: &Value) -> bool {
    value.is_number() || value.as_str().is_some_and(|s| !s.trim().is_empty())
}

pub(super) fn retain_credits(
    previous: &str,
    incoming: &str,
    source: &str,
    id: &str,
) -> Option<String> {
    if previous == incoming || matches!(source, "" | "local" | "network" | "radio" | "podcast") {
        return None;
    }
    let old: Value = serde_json::from_str(previous).ok()?;
    let mut new: Value = serde_json::from_str(incoming).ok()?;
    if [&old, &new]
        .iter()
        .any(|row| row["source"] != source || row["id"] != id)
    {
        return None;
    }
    let mut changed = false;
    if !usable_id(&new["albumId"])
        && !usable_id(&new["albumObj"]["id"])
        && old["album"].as_str().is_some_and(|n| !n.trim().is_empty())
        && old["album"] == new["album"]
        && let Some(known) = [&old["albumId"], &old["albumObj"]["id"]]
            .into_iter()
            .find(|id| usable_id(id))
    {
        new["albumId"] = known.clone();
        changed = true;
    }
    let same_display = old["artist"].as_str().is_some_and(|s| !s.trim().is_empty())
        && old["artist"] == new["artist"];
    let explicit_solo = usable_id(&new["artistId"]);
    if let Some(credits) = new
        .get_mut("artists")
        .and_then(Value::as_array_mut)
        .filter(|a| !a.is_empty())
    {
        for at in 0..credits.len() {
            let Some(name) = credits[at]["name"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
            else {
                continue;
            };
            if usable_id(&credits[at]["id"])
                || (credits.len() == 1 && explicit_solo)
                || credits.iter().filter(|c| c["name"] == name).count() != 1
            {
                continue;
            }
            let mut same = old["artists"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|a| a["name"] == name);
            if let Some(a) = same.next()
                && same.next().is_none()
                && usable_id(&a["id"])
            {
                credits[at]["id"] = a["id"].clone();
                changed = true;
            } else if credits.len() == 1
                && old["artists"].as_array().is_none_or(|a| a.len() <= 1)
                && old["artist"] == name
                && usable_id(&old["artistId"])
            {
                credits[at]["id"] = old["artistId"].clone();
                changed = true;
            }
        }
    } else if same_display && !usable_id(&new["artistId"]) {
        if let Some(credits) = old["artists"]
            .as_array()
            .filter(|a| a.iter().any(|v| usable_id(&v["id"])))
        {
            new["artists"] = Value::Array(credits.clone());
            changed = true;
        }
        if usable_id(&old["artistId"]) {
            new["artistId"] = old["artistId"].clone();
            changed = true;
        }
    }
    changed.then(|| new.to_string())
}
