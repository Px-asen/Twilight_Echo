//! Receiver management is opt-in and session-only. Stopping revokes the
//! current token, closes streams and discards the invitation. The long-lived TLS
//! identity uses the bridge library's protected identity file.
use super::*;
use std::net::{IpAddr, SocketAddr};
use twilight_bridge::{
    BridgeAudioFormat, BridgeReceiverServer, BridgeReceiverSink, NativeReceiverSink,
    RemoteTlsIdentity,
};
pub(super) struct Listening {
    pub server: BridgeReceiverServer,
    pub sink: Arc<NativeReceiverSink>,
    pub invitation: String,
}
impl TwilightRuntime {
    pub async fn desktop_bridge_invitation(&self) -> Option<String> {
        self.zones
            .desktop_bridge
            .host
            .lock()
            .await
            .as_ref()
            .map(|h| h.invitation.clone())
    }
    pub async fn desktop_host_output(
        &self,
        revision: u64,
        enable: bool,
        rate: u32,
    ) -> CoreResult<OutputBridgeState> {
        let locale = self.app().resolved_locale();
        let d = &self.zones.desktop_bridge;
        let _lane = d.lane.lock().await;
        if d.revision.load(Ordering::Acquire) != revision {
            return Err(CoreError::Conflict(
                crate::i18n::pick(locale, "输出已变化，请刷新", "Output changed; please refresh")
                    .into(),
            ));
        }
        if !enable {
            if let Some(mut old) = d.host.lock().await.take() {
                old.server.shutdown().await;
                old.sink.flush()
            }
            d.revision.fetch_add(1, Ordering::AcqRel);
            return Ok(self.desktop_bridge_state().await);
        }
        if d.host.lock().await.is_some() {
            return Ok(self.desktop_bridge_state().await);
        }
        if !matches!(self.zones.active_zone(), ActiveAudioZone::Local) {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "请先退出输出桥或投屏，再开启接收",
                    "Please exit Audio Bridge or Cast before enabling receiving",
                )
                .into(),
            ));
        }
        if ![44100, 48000, 88200, 96000, 176400, 192000].contains(&rate) {
            return Err(CoreError::invalid_arg(crate::i18n::pick(
                locale,
                "不支持的接收采样率",
                "Unsupported receive sample rate",
            )));
        }
        let app = self.app();
        let n = app
            .playback()
            .native()
            .ok_or_else(|| {
                CoreError::NotFound(
                    crate::i18n::pick(locale, "音频引擎尚未就绪", "Audio engine is not ready yet")
                        .into(),
                )
            })?;
        let settings = app.settings().snapshot();
        if tae::is_default_device_alias(&settings.audio_device) || settings.audio_device.is_empty()
        {
            return Err(CoreError::invalid_arg(crate::i18n::pick(
                locale,
                "请先在音频设置中明确选择 DAC",
                "Please select an explicit DAC in audio settings first",
            )));
        }
        let options = n.engine.enumerate_devices()?;
        if !options.iter().any(|v| v.id == settings.audio_device) {
            return Err(CoreError::Conflict(
                crate::i18n::pick(
                    locale,
                    "接收 DAC 未连接，当前播放保持不变",
                    "Receive DAC is not connected; current playback remains unchanged",
                )
                .into(),
            ));
        }
        let cfg = crate::playback::profile_local_output(&settings)?;
        let format = BridgeAudioFormat::new(rate, 2, BridgeWireFormat::Float32Le, 3)?;
        let sink = Arc::new(NativeReceiverSink::new(
            cfg.output.as_str(),
            cfg.device_id,
            format,
            32768,
        ));
        let advertised = lan_address(locale)?;
        let identity = RemoteTlsIdentity::load_or_generate(
            &app.paths().data_dir.join("bridge-output-identity.json"),
            "Twilight Echo",
        )?;
        let token = twilight_bridge::generate_bridge_token()?;
        app.playback().stop()?;
        let server = BridgeReceiverServer::start(
            SocketAddr::from(([0, 0, 0, 0], 0)),
            identity,
            "Twilight Echo",
            token,
            sink.clone(),
        )
        .await?;
        let invitation = server.uri_for_host(&advertised.to_string()).to_uri_string();
        *d.host.lock().await = Some(Listening {
            server,
            sink,
            invitation,
        });
        d.revision.fetch_add(1, Ordering::AcqRel);
        Ok(self.desktop_bridge_state().await)
    }
}
fn lan_address(locale: crate::i18n::AppLocale) -> CoreResult<IpAddr> {
    // Kernel routing lookup only: UDP connect sends no packet. No address or
    // token is sent to a discovery service.
    let socket = std::net::UdpSocket::bind("0.0.0.0:0")?;
    socket.connect("192.0.2.1:9")?;
    let ip = socket.local_addr()?.ip();
    if ip.is_unspecified() || ip.is_loopback() {
        return Err(CoreError::Conflict(
            crate::i18n::pick(
                locale,
                "没有可用于接收的局域网地址",
                "No LAN address available for receiving",
            )
            .into(),
        ));
    }
    Ok(ip)
}
