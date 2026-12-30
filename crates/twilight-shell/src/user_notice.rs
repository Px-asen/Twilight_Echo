//! Friendly copy for errors crossing the string-only plugin and setup bridges.
use gpui::{Div, ParentElement, Styled, div, px};
use twilight_ui::{UiLocale, l, overlays::TechnicalDetails};
use twilight_core::twilight_plugins::redact_sensitive_text;

pub struct Notice {
    pub title: String,
    pub advice: String,
    pub details: String,
}

fn cause(raw: &str, locale: UiLocale) -> (&'static str, &'static str) {
    let s = raw.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| s.contains(word));
    let pick = |zh, en| l(locale, zh, en);
    if has(&["0x80070005", "拒绝访问", "access is denied", "os error 5)", "permission denied"]) {
        (pick("没有访问权限", "Access denied"),
         pick("系统拒绝了访问。请检查文件夹权限，或选择可写的位置。", "Check folder permissions or choose a writable location."))
    } else if has(&["0x80070020", "0x80070021", "os error 32)", "os error 33)", "sharing violation", "being used by another process", "文件被占用", "另一个程序正在使用"]) {
        (pick("文件被占用", "File in use"),
         pick("其他程序正在使用这个文件。请关闭占用它的程序后重试。", "Close the other app using this file, then retry."))
    } else if has(&["rate_limit", "rate limit", "too many requests", "429", "50000005", "风控", "频繁", "限流", "操作异常"]) {
        (pick("平台限制了请求", "Requests limited"),
         pick("平台暂时限制了访问。请稍后再试，避免连续提交。", "The service is limiting requests. Wait before trying again."))
    } else if has(&["不完整", "读取中断", "分页", "读取期间发生变化", "incomplete"]) {
        (pick("歌单数据不完整", "Incomplete playlist"),
         pick("条目缺失或歌单已变化。请确认账号有权访问，重新读取或用文件导入。", "Entries are missing or changed. Check access, reload the playlist or import a file."))
    } else if has(&["未登录", "请先登录", "登录失效", "登录已过期", "重新登录", "not logged in", "unauthorized", "login required", "401"]) {
        (pick("需要登录", "Sign-in required"),
         pick("音源未登录或登录已失效。请在音源设置中登录后重试。", "Your session is missing or expired. Sign in to the provider and retry."))
    } else if has(&["queue full", "import queue", "正在读取，请先取消"]) {
        (pick("音源正忙", "Provider busy"),
         pick("还有请求在等待处理。请等待读取结束，或取消后重试。", "Other requests are pending. Wait for the read to finish or cancel and retry."))
    } else if has(&["网络", "连接", "超时", "network", "timeout", "timed out", "offline", "econn", "fetch failed", "dns", "502", "503", "504"]) {
        (pick("网络连接失败", "Connection failed"),
         pick("音源未能及时响应。请检查网络和代理设置后重试。", "The provider did not respond. Check your connection and proxy, then retry."))
    } else if has(&["读取已取消", "request aborted", "cancelled"]) {
        (pick("已取消读取", "Read cancelled"),
         pick("已读条目仍在预览中。重新读取完整歌单后才能保存。", "The partial preview is kept. Read the full playlist before saving."))
    } else if has(&["分享链接", "歌单 id", "invalid url", "链接"]) {
        (pick("无法识别歌单链接", "Playlist link not recognized"),
         pick("请粘贴完整的歌单分享链接，不要包含账号凭据。", "Paste the full playlist share link without credentials."))
    } else if has(&["circuit breaker open"]) {
        (pick("音源暂时不可用", "Provider temporarily unavailable"),
         pick("连续多次请求失败，请稍后重试。", "Several requests failed. Try again later."))
    } else {
        (pick("操作未完成", "Could not complete the action"),
         pick("请检查当前设置后重试。若仍然失败，可展开技术详情查看原因。", "Check your settings and retry. For more information, open the technical details."))
    }
}

/// The bridge retains the original deadline across polling and reopening the modal.
pub fn remaining(raw: &str, failed_ms: i64, now_ms: i64) -> u64 {
    let Some((head, _)) = raw.split_once("ms remaining)") else { return 0 };
    let Some((_, ms)) = head.rsplit_once('(') else { return 0 };
    let Ok(span) = ms.parse::<i64>() else { return 0 };
    let until = failed_ms.saturating_add(span);
    (until.saturating_sub(now_ms).max(0) as u64).div_ceil(1000)
}

pub fn import_notice(locale: UiLocale, raw: &str, first: &str, seconds: u64) -> Notice {
    let (head, last) = raw.rsplit_once("\nlast: ").unwrap_or((raw, raw));
    let original = head.split_once("\nfirst: ").map_or(first, |(_, s)| s);
    let (name, advice) = cause(last, locale);
    let mut title = name.to_owned();
    if seconds > 0 {
        title = if locale.is_en() { format!("Cooling down · retry in {seconds}s") }
            else { format!("音源冷却中 · {seconds} 秒后可重试") };
    } else if raw.contains("ms remaining)") {
        title = l(locale, "冷却已结束，可以重试", "Ready to retry").into();
    }
    let mut lines = Vec::new();
    if !original.is_empty() && original != last {
        lines.push(format!("{}{}", l(locale, "首次失败：", "First failure: "), cause(original, locale).0));
    }
    if title != name {
        lines.push(format!("{}{}", l(locale, "最近失败：", "Last failure: "), name));
    }
    lines.push(advice.into());
    let details = if !first.is_empty() && !raw.contains(first) {
        format!("{first}\n{raw}")
    } else { raw.to_owned() };
    Notice { title, advice: lines.join("\n"), details: redact_sensitive_text(&details) }
}

pub fn setup_message(locale: UiLocale, raw: &str, id: &'static str) -> Div {
    let body = div().flex().flex_col().min_w_0().gap(px(4.));
    let plain = match raw {
        "试听完成" => Some(l(locale, "试听完成", "Test playback finished")),
        "当前输出后端不支持独占模式" => Some(l(locale, "当前输出后端不支持独占模式", "This output does not support exclusive mode")),
        "未能切换桌面歌词窗口" => Some(l(locale, "未能切换桌面歌词窗口", "Could not switch the desktop lyrics window")),
        "音频引擎不可用，响度设置未更改" => Some(l(locale, "音频引擎不可用，响度设置未更改", "Audio engine unavailable. Loudness settings were not changed.")),
        _ => None,
    };
    if let Some(msg) = plain { return body.child(msg); }
    let (title, advice) = cause(raw, locale);
    body.child(format!("{title} · {advice}"))
        .child(TechnicalDetails { id, text: redact_sensitive_text(raw) })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn user_notice_unknown_and_legacy_pcm_reasons_are_localized() {
        use twilight_core::i18n::AppLocale;
        for (code, raw) in [("future_code", "Some internal reason"),
            ("", "Lossless PCM decoded through non-identical PCM format: int16")] {
            let [label, explanation, fix, details] = crate::hifi_signal::signal_reason(
                AppLocale::ZhCn, code, raw, "",
            );
            assert!(!label.is_empty() && !explanation.is_empty() && !fix.is_empty());
            assert!(!label.contains(raw) && !explanation.contains(raw));
            assert_eq!(details, raw);
        }
    }
    #[test]
    fn user_notice_keeps_diagnostics_out_of_visible_copy() {
        let raw = "plugin circuit open: plugin com.private metadata circuit breaker open (82426ms remaining)\nfirst: timeout\nlast: 429 token=abc";
        assert_eq!(remaining(raw, 500, 500), 83);
        assert_eq!(remaining(raw, 500, 82925), 1);
        assert_eq!(remaining(raw, 500, 82926), 0);
        let n = import_notice(UiLocale::ZhCn, raw, "", 83);
        assert!(n.title.contains("83 秒") && n.advice.contains("网络") && n.advice.contains("限制"));
        assert!(!n.advice.contains("com.private") && !n.details.contains("abc"));
        assert_eq!(cause("Windows API error: 0x80070005", UiLocale::ZhCn).0, "没有访问权限");
        assert_eq!(cause("0x80070020", UiLocale::EnUs).0, "File in use");
        assert_eq!(cause("请先登录", UiLocale::ZhCn).0, "需要登录");
        assert_eq!(cause("歌单不完整", UiLocale::EnUs).0, "Incomplete playlist");
    }
}
