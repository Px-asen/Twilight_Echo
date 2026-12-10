//! Profile fields used by both the account page and account-scoped library persistence.
use serde_json::Value;

pub fn account_id(profile: &Value) -> Option<String> {
    ["userId", "id"].into_iter().find_map(|key| match &profile[key] {
        Value::String(id) if !id.is_empty() => Some(id.clone()),
        Value::Number(id) => Some(id.to_string()),
        _ => None,
    })
}

pub fn avatar_url(profile: &Value) -> Option<&str> {
    ["avatarUrl", "avatar"].into_iter().find_map(|key| {
        profile[key].as_str().filter(|value| !value.is_empty())
    })
}
