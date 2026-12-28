//! Which pages an official sign-in window may show, and which of its cookies are the session.
//! Every platform's browser host answers to this.
pub(crate) const OFFICIAL: &str = "https://music.163.com/#/login";
pub(crate) const CANCEL: &str = "已取消网易云官方登录";
pub(crate) const QQ_OFFICIAL: &str = "https://y.qq.com/n/ryqq/";
pub(crate) const QQ_CANCEL: &str = "已取消 QQ 音乐官方登录";

#[derive(Clone, Copy)]
pub(crate) struct SignInSpec {
    pub title: &'static str,
    pub initial_url: &'static str,
    pub cookie_url: &'static str,
    pub cancel_msg: &'static str,
    pub timeout_msg: &'static str,
    pub origin_ok: fn(&str) -> bool,
    pub cookie_names: &'static [&'static str],
    pub extract: fn(Vec<(String, String, String)>) -> Option<String>,
}

pub(crate) const NCM_SPEC: SignInSpec = SignInSpec {
    title: "网易云音乐登录",
    initial_url: OFFICIAL,
    cookie_url: "https://music.163.com/",
    cancel_msg: CANCEL,
    timeout_msg: "网易云官方登录超时",
    origin_ok,
    cookie_names: &["MUSIC_U", "__csrf", "NMTID", "MUSIC_A"],
    extract: ncm_session_value,
};

pub(crate) const NCM_SPEC_EN: SignInSpec = SignInSpec {
    title: "NetEase Cloud Music Sign-In",
    initial_url: OFFICIAL,
    cookie_url: "https://music.163.com/",
    cancel_msg: "NetEase Cloud Music official sign-in cancelled",
    timeout_msg: "NetEase Cloud Music official sign-in timed out",
    origin_ok,
    cookie_names: &["MUSIC_U", "__csrf", "NMTID", "MUSIC_A"],
    extract: ncm_session_value,
};

pub(crate) const QQ_SPEC: SignInSpec = SignInSpec {
    title: "QQ 音乐登录",
    initial_url: QQ_OFFICIAL,
    cookie_url: "https://y.qq.com/",
    cancel_msg: QQ_CANCEL,
    timeout_msg: "QQ 音乐官方登录超时",
    origin_ok: qq_origin_ok,
    cookie_names: &[
        "login_type",
        "qqmusic_uin",
        "wxuin",
        "uin",
        "qqmusic_key",
        "qm_keyst",
    ],
    extract: qq_session_value,
};

pub(crate) const QQ_SPEC_EN: SignInSpec = SignInSpec {
    title: "QQ Music Sign-In",
    initial_url: QQ_OFFICIAL,
    cookie_url: "https://y.qq.com/",
    cancel_msg: "QQ Music official sign-in cancelled",
    timeout_msg: "QQ Music official sign-in timed out",
    origin_ok: qq_origin_ok,
    cookie_names: &[
        "login_type",
        "qqmusic_uin",
        "wxuin",
        "uin",
        "qqmusic_key",
        "qm_keyst",
    ],
    extract: qq_session_value,
};

pub(crate) fn origin_ok(raw: &str) -> bool {
    url::Url::parse(raw).is_ok_and(|u| {
        u.scheme() == "https"
            && u.username().is_empty()
            && u.password().is_none()
            && u.port_or_known_default() == Some(443)
            && u.host_str()
                .is_some_and(|h| h == "music.163.com" || h.ends_with(".music.163.com"))
    })
}
pub(crate) fn qq_origin_ok(raw: &str) -> bool {
    url::Url::parse(raw).is_ok_and(|u| {
        u.scheme() == "https"
            && u.username().is_empty()
            && u.password().is_none()
            && u.port_or_known_default() == Some(443)
            && u.host_str().is_some_and(|h| {
                matches!(
                    h,
                    "y.qq.com" | "graph.qq.com" | "open.weixin.qq.com" | "ssl.ptlogin2.graph.qq.com"
                ) || h.ends_with(".ptlogin2.qq.com")
            })
    })
}
// The provider's own four session values, from this dialog's in-private profile only.
fn ncm_session_value(rows: Vec<(String, String, String)>) -> Option<String> {
    session_value(rows)
}
fn session_value(rows: impl IntoIterator<Item = (String, String, String)>) -> Option<String> {
    let mut values = std::collections::BTreeMap::new();
    for (name, domain, value) in rows {
        if matches!(name.as_str(), "MUSIC_U" | "__csrf" | "NMTID" | "MUSIC_A")
            && domain.trim_start_matches('.') == "music.163.com"
            && !value.is_empty()
            && !value.contains([';', '\r', '\n'])
        {
            values.insert(name, value);
        }
    }
    values.contains_key("MUSIC_U").then(|| {
        values
            .into_iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join(";")
    })
}
fn qq_session_value(rows: Vec<(String, String, String)>) -> Option<String> {
    let mut values = std::collections::BTreeMap::new();
    for (name, domain, value) in rows {
        let host = domain.trim_start_matches('.');
        if (host == "qq.com" || host.ends_with(".qq.com"))
            && !value.is_empty()
            && !value.contains([';', '\r', '\n'])
        {
            values.insert(name, value);
        }
    }
    let account_type = values.get("login_type")?.as_str();
    if account_type != "1" && account_type != "2" {
        return None;
    }
    let raw_id = values
        .get("qqmusic_uin")
        .filter(|s| !s.is_empty())
        .or_else(|| {
            values.get(if account_type == "2" { "wxuin" } else { "uin" })
        })?;
    let musicid = raw_id.strip_prefix('o').unwrap_or(raw_id);
    if musicid.is_empty()
        || musicid.len() > 20
        || !musicid.bytes().all(|b| b.is_ascii_digit())
        || musicid.bytes().all(|b| b == b'0')
    {
        return None;
    }
    let musickey = values
        .get("qqmusic_key")
        .filter(|s| !s.is_empty())
        .or_else(|| values.get("qm_keyst").filter(|s| !s.is_empty()))?;
    let login_type: u8 = if account_type == "2" { 1 } else { 2 };
    Some(
        serde_json::json!({
            "musicid": musicid,
            "str_musicid": musicid,
            "musickey": musickey,
            "loginType": login_type
        })
        .to_string(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn official_origin_and_private_session_boundary() {
        assert!(origin_ok(OFFICIAL));
        assert!(origin_ok("https://log.music.163.com/w"));
        for bad in [
            "file:///music.163.com/",
            "https://music.163.com.example/",
            "http://music.163.com/",
            "https://a@music.163.com/",
        ] {
            assert!(!origin_ok(bad));
        }
        let r = |k: &str, d: &str, v: &str| (k.to_owned(), d.to_owned(), v.to_owned());
        assert!(
            session_value([
                r("MUSIC_A", "music.163.com", "guest"),
                r("MUSIC_U", "example.com", "ignore")
            ])
            .is_none()
        );
        assert_eq!(
            session_value([
                r("unrelated", "music.163.com", "drop"),
                r("MUSIC_U", ".music.163.com", "fixture")
            ])
            .as_deref(),
            Some("MUSIC_U=fixture")
        );
    }
    #[test]
    fn qqmusic_origin_and_cookie_credential_extraction() {
        assert_eq!(QQ_SPEC.title, "QQ 音乐登录");
        assert_eq!(QQ_SPEC.initial_url, QQ_OFFICIAL);
        assert_eq!(QQ_SPEC.cookie_url, "https://y.qq.com/");
        assert!(QQ_SPEC.cookie_names.contains(&"qqmusic_key"));
        assert!(QQ_SPEC.cookie_names.contains(&"qm_keyst"));
        assert!(qq_origin_ok(QQ_OFFICIAL));
        assert!(qq_origin_ok("https://graph.qq.com/oauth2.0/authorize"));
        assert!(qq_origin_ok("https://open.weixin.qq.com/connect/qrconnect"));
        assert!(qq_origin_ok("https://xui.ptlogin2.qq.com/cgi-bin/xlogin"));
        for bad in [
            "http://y.qq.com/",
            "https://y.qq.com.evil.example/",
            "https://user@y.qq.com/",
            "https://music.163.com/",
        ] {
            assert!(!qq_origin_ok(bad));
        }
        let r = |k: &str, d: &str, v: &str| (k.to_owned(), d.to_owned(), v.to_owned());
        assert!(qq_session_value(vec![
            r("login_type", ".y.qq.com", "1"),
            r("qqmusic_uin", ".y.qq.com", "00000"),
            r("qqmusic_key", ".y.qq.com", "valid"),
        ]).is_none());
        let extracted: serde_json::Value = serde_json::from_str(
            &qq_session_value(vec![
                r("login_type", ".y.qq.com", "2"),
                r("wxuin", ".qq.com", "o123456789"),
                r("qm_keyst", ".y.qq.com", "wx_secret_key"),
            ])
            .expect("valid wx qq credential"),
        )
        .unwrap();
        assert_eq!(extracted["musicid"], "123456789");
        assert_eq!(extracted["str_musicid"], "123456789");
        assert_eq!(extracted["musickey"], "wx_secret_key");
        assert_eq!(extracted["loginType"], 1);
    }
}
