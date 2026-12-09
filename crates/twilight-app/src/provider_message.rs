//! Keep deep provider/JavaScript errors in diagnostics; the visible status shows the authored reason.
pub(crate) fn display(raw: &str) -> String {
    fn unwrap(mut s: &str) -> &str {
        while let Some(detail) = [
            "state conflict: ", "plugin error: ", "plugin runtime error: ", "JS runtime error: ",
            "invalid input: ", "Error: ", "UserActionRequired: ",
        ].iter().find_map(|p|s.strip_prefix(p)) { s=detail.trim_start(); }
        s
    }
    let first=raw.lines().map(str::trim).find(|s| !s.is_empty()).unwrap_or("音源请求失败");
    let reason=unwrap(first);
    let message=if let Some((source,nested))=reason.split_once('：') {
        format!("{source}：{}",unwrap(nested))
    } else {reason.to_owned()};
    twilight_core::twilight_plugins::redact_sensitive_text(&message)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keeps_the_recording_service_reason_not_its_javascript_stack(){
        let error="plugin error: JS runtime error: JS runtime error: Error: 汽水音乐未登录，请先扫码登录\n    at requireAuth (plugin://index.mjs:747:32)";
        assert_eq!(display(error),"汽水音乐未登录，请先扫码登录");
        assert_eq!(display(&format!("state conflict: 汽水：{error}")),"汽水：汽水音乐未登录，请先扫码登录");
        assert_eq!(display("plugin runtime error: JS runtime error: UserActionRequired: 请确认免责声明"),"请确认免责声明");
        assert_eq!(display("媒体返回 HTTP 503：请重试"),"媒体返回 HTTP 503：请重试");
    }
}
