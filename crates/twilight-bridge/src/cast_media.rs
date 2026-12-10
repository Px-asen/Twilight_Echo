//! An upstream selected for Cast is never passed directly to the segment decoder.
use crate::{BridgeError, BridgeResult};
use reqwest::Url;
use std::{net::IpAddr, path::Path};
use tokio::io::AsyncWriteExt;

pub fn authorize_cast_upstream(value: &str) -> BridgeResult<Url> {
    let url =
        Url::parse(value).map_err(|_| BridgeError::InvalidArgument("无效的投送地址".into()))?;
    let host = url.host_str().unwrap_or_default().trim_matches(['[', ']']);
    let forbidden = host.is_empty()
        || host.eq_ignore_ascii_case("localhost")
        || host.to_ascii_lowercase().ends_with(".localhost")
        || match host.parse::<IpAddr>() {
            Ok(IpAddr::V4(ip)) => {
                ip.is_private() || ip.is_link_local() || ip.is_loopback() || ip.is_unspecified()
            }
            Ok(IpAddr::V6(ip)) => {
                ip.is_loopback()
                    || ip.is_unspecified()
                    || ip.is_unique_local()
                    || ip.is_unicast_link_local()
                    || ip.to_ipv4_mapped().is_some_and(|v| {
                        v.is_loopback() || v.is_private() || v.is_link_local() || v.is_unspecified()
                    })
            }
            Err(_) => false,
        };
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
        || forbidden
    {
        return Err(BridgeError::Unauthorized(
            "不支持将此地址作为远端投送媒体".into(),
        ));
    }
    Ok(url)
}

/// Stage an authorized remote CUE container in the caller's private temporary directory.
pub async fn stage_cast_upstream(url: &str, destination: &Path) -> BridgeResult<()> {
    let url = authorize_cast_upstream(url)?;
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()?;
    let mut response = client
        .get(url)
        .send()
        .await
        .map_err(reqwest::Error::without_url)?;
    if !response.status().is_success() {
        return Err(BridgeError::Protocol(format!(
            "投送音源读取失败（HTTP {}）",
            response.status().as_u16()
        )));
    }
    let mut file = tokio::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(destination)
        .await?;
    while let Some(bytes) = response
        .chunk()
        .await
        .map_err(reqwest::Error::without_url)?
    {
        file.write_all(&bytes).await?;
    }
    file.flush().await?;
    Ok(())
}
