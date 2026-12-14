//! Workshop downloads are shared, but Steam keeps a subscription list per account.
use super::{local_dir, safe_tree, text};
use std::path::PathBuf;

#[cfg(windows)]
fn active_account() -> Option<(PathBuf, u32)> {
    use windows_registry::CURRENT_USER;
    let steam = CURRENT_USER.open(r"Software\Valve\Steam").ok()?;
    let account = steam
        .open("ActiveProcess")
        .ok()?
        .get_u32("ActiveUser")
        .ok()?;
    Some((steam.get_string("SteamPath").ok()?.into(), account))
}

#[cfg(not(windows))]
fn active_account() -> Option<(PathBuf, u32)> {
    None
}

pub(super) fn active_subscriptions() -> Vec<String> {
    active_account()
        .and_then(|(root, account)| subscriptions(root, account))
        .unwrap_or_default()
}

fn subscriptions(root: PathBuf, account: u32) -> Option<Vec<String>> {
    // Never guess from other userdata directories or the machine-wide appworkshop file.
    if account == 0 || !local_dir(&root) {
        return None;
    }
    let path = root.join(format!("userdata/{account}/ugc/431960_subscriptions.vdf"));
    if !safe_tree(&path) {
        return None;
    }
    parse_subscriptions(&text(&path, 4 * 1024 * 1024)?)
}

// Steam's subscription VDF contains flat, numbered records with numeric values.
// Only accept complete records and turn published IDs into decimal path components.
fn parse_subscriptions(raw: &str) -> Option<Vec<String>> {
    let mut tokens = raw.trim_start_matches('\u{feff}').split_ascii_whitespace();
    if tokens.next()? != r#""subscribedfiles""# || tokens.next()? != "{" {
        return None;
    }
    let mut ids = Vec::new();
    let mut wallpaper_engine = false;
    loop {
        let key = tokens.next()?;
        if key == "}" {
            return (wallpaper_engine && tokens.next().is_none()).then_some(ids);
        }
        let value = tokens.next()?;
        if key == r#""appid""# {
            wallpaper_engine = value == r#""431960""#;
        } else if value == "{" {
            key.trim_matches('"').parse::<u32>().ok()?;
            let mut id = None;
            let mut disabled = false;
            loop {
                let field = tokens.next()?;
                if field == "}" {
                    break;
                }
                let val = tokens.next()?.trim_matches('"');
                match field {
                    r#""publishedfileid""# => id = val.parse::<u64>().ok(),
                    r#""disabled_locally""# => disabled = val != "0",
                    _ => (),
                }
            }
            if let Some(id) = id.filter(|&n| n != 0 && !disabled) {
                ids.push(id.to_string());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::wallpaper::Catalog;
    use std::fs;

    #[test]
    #[ignore = "requires Steam with the current account's subscriptions fully downloaded"]
    fn installed_workshop_catalog_matches_active_subscriptions() {
        let temp = tempfile::tempdir().unwrap();
        let expected = active_subscriptions()
            .into_iter()
            .collect::<std::collections::BTreeSet<_>>();
        assert!(!expected.is_empty());
        let data = Catalog::new(false, temp.path()).scan();
        let items = data["items"].as_array().unwrap();
        let workshop = items
            .iter()
            .filter_map(|item| {
                item["workshopid"]
                    .as_str()
                    .filter(|id| !id.is_empty())
                    .map(str::to_owned)
            })
            .collect::<std::collections::BTreeSet<_>>();
        eprintln!(
            "subscriptions={}, workshop={}, total={}",
            expected.len(),
            workshop.len(),
            items.len()
        );
        assert!(expected == workshop);
    }

    #[test]
    fn subscription_file_must_belong_to_wallpaper_engine_and_be_complete() {
        let vdf = r#""subscribedfiles" {
            "appid" "431960"
            "time_last_updated" "101"
            "0" { "publishedfileid" "42" "time_subscribed" "102" "disabled_locally" "0" }
            "1" { "disabled_locally" "1" "publishedfileid" "43" }
            "2" { "publishedfileid" "../44" }
            "3" { "publishedfileid" "5000000000" }
        }"#;
        assert_eq!(parse_subscriptions(vdf).unwrap(), ["42", "5000000000"]);
        assert!(parse_subscriptions(&vdf.replace("431960", "999")).is_none());
        assert!(parse_subscriptions(vdf.trim_end_matches('}')).is_none());
    }

    #[test]
    fn shared_downloads_follow_the_active_account_across_libraries() {
        let temp = tempfile::tempdir().unwrap();
        let steam = temp.path().join("Steam");
        let library = temp.path().join("Library");
        for (user, id) in [(1, 41), (2, 42)] {
            let ugc = steam.join(format!("userdata/{user}/ugc"));
            fs::create_dir_all(&ugc).unwrap();
            fs::write(
                ugc.join("431960_subscriptions.vdf"),
                format!(
                    r#""subscribedfiles" {{ "appid" "431960"
                    "0" {{ "publishedfileid" "{id}" }} "1" {{ "publishedfileid" "43" }}
                }}"#
                ),
            )
            .unwrap();
        }
        for name in [
            "workshop/content/431960/41",
            "workshop/content/431960/42",
            "workshop/content/431960/43",
            "workshop/content/431960/44",
            "common/wallpaper_engine/projects/defaultprojects/default",
            "common/wallpaper_engine/projects/myprojects/local",
        ] {
            let dir = library.join("steamapps").join(name);
            fs::create_dir_all(&dir).unwrap();
            fs::write(
                dir.join("project.json"),
                r#"{"type":"video","file":"a.mp4"}"#,
            )
            .unwrap();
            fs::write(dir.join("a.mp4"), b"test").unwrap();
        }
        let catalog = Catalog::new(true, temp.path());
        let scan = |account| {
            let ids = subscriptions(steam.clone(), account).unwrap_or_default();
            let data = catalog.scan_with_steam(vec![steam.clone(), library.clone()], &ids);
            data["items"]
                .as_array()
                .unwrap()
                .iter()
                .map(|i| {
                    (
                        i["title"].as_str().unwrap().to_owned(),
                        i["id"].as_str().unwrap().to_owned(),
                    )
                })
                .collect::<std::collections::BTreeMap<_, _>>()
        };
        let first = scan(1);
        assert_eq!(
            first.keys().collect::<Vec<_>>(),
            ["41", "43", "default", "local"]
        );
        catalog.apply(&first["41"]).unwrap();
        let second = scan(2);
        assert_eq!(
            second.keys().collect::<Vec<_>>(),
            ["42", "43", "default", "local"]
        );
        assert_eq!(first["43"], second["43"]);
        assert!(catalog.clip().is_none());
        assert!(catalog.apply(&first["41"]).is_err());
        for account in [0, 3] {
            let local = scan(account);
            assert_eq!(local.keys().collect::<Vec<_>>(), ["default", "local"]);
        }
    }
}
