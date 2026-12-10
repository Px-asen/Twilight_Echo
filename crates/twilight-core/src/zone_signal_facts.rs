//! Source, decoder, graph and receiver observations projected into the original signal stages.
use super::*;
use crate::i18n::{AppLocale, pick};
pub(super) struct Native {
    pub playback: tae::PlaybackInfo,
    pub graph: tae::types::DspGraphStatus,
}
impl Native {
    pub(super) fn read(e: &tae::Engine) -> Option<Self> {
        Some(Self {
            playback: e.playback_info().ok()?,
            graph: e.dsp_graph_status().ok()?,
        })
    }
}
fn rate(v: u32) -> String {
    if v == 0 {
        String::new()
    } else if v >= 1_000_000 {
        format!("{} MHz", f64::from(v) / 1_000_000.)
    } else {
        format!("{} kHz", f64::from(v) / 1000.)
    }
}
fn audio(rate_hz: u32, bits: u32) -> String {
    let r = rate(rate_hz);
    if bits > 0 && !r.is_empty() {
        format!("{r} / {bits} bit")
    } else {
        r
    }
}
fn join(a: &str, b: &str) -> String {
    [a, b]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}
fn node(
    id: &str,
    stage: &str,
    stage_label: &str,
    label: &str,
    value: String,
    tone: ZoneSignalTone,
    detail: Vec<String>,
) -> ZoneSignalNode {
    ZoneSignalNode {
        id: id.into(),
        stage_id: stage.into(),
        stage_label: stage_label.into(),
        label: label.into(),
        value,
        tone,
        detail,
    }
}
pub(super) fn project(
    id: &str,
    owner: &str,
    remote: bool,
    connected: bool,
    native: Option<&Native>,
    receiver: Option<&BridgeReceiverFacts>,
    peer: Option<&str>,
    entry: Option<&ZoneQueueEntry>,
    locale: AppLocale,
) -> ZoneSignalPathSnapshot {
    use ZoneSignalTone::*;
    let empty = tae::PlaybackInfo::default();
    let p = native.map(|n| &n.playback).unwrap_or(&empty);
    let empty_graph = tae::types::DspGraphStatus::default();
    let graph = native.map(|n| &n.graph).unwrap_or(&empty_graph);
    let source_rate = if p.source_sample_rate > 0 {
        p.source_sample_rate
    } else {
        entry.and_then(|e| e.sample_rate).unwrap_or(0)
    };
    let source_bits = if p.source_bit_depth > 0 {
        p.source_bit_depth
    } else {
        entry.and_then(|e| e.bit_depth).unwrap_or(0)
    };
    let codec = if !p.codec.is_empty() {
        p.codec.as_str()
    } else {
        entry.and_then(|e| e.codec.as_deref()).unwrap_or("")
    };
    let playing = p.source_sample_rate > 0;
    let ordinary = if playing { Exact } else { Idle };
    let core = pick(locale, "此电脑", "This Computer");
    let mut nodes = vec![node(
        "source",
        "core",
        core,
        pick(locale, "音源", "Source"),
        if source_rate > 0 {
            join(&codec.to_uppercase(), &audio(source_rate, source_bits))
        } else {
            pick(locale, "尚未播放", "Not Playing").into()
        },
        ordinary,
        if playing {
            vec![
                format!("{} {}", p.source_channels, pick(locale, "声道", "channels")),
                p.codec.to_uppercase(),
            ]
        } else {
            vec![
                pick(
                    locale,
                    "开始播放后显示实际格式",
                    "Actual format appears after playback starts",
                )
                .into(),
            ]
        },
    )];
    let dsd = p.is_dsd || p.source_bit_depth == 1;
    let dop = dsd && p.dsd_mode == "dop";
    let native_dsd = dsd && p.dsd_mode == "native";
    let decoded_changed = if dop {
        p.decoded_sample_rate > 0
            && p.decoded_sample_rate.saturating_mul(16) != p.source_sample_rate
    } else if native_dsd {
        p.dsd_rate > 0 && p.dsd_rate != p.source_sample_rate
    } else {
        dsd || p.decoded_sample_rate > 0 && p.decoded_sample_rate != p.source_sample_rate
    };
    let decoded = if !playing {
        pick(locale, "尚未解码", "Not Decoded").into()
    } else if dop {
        join("DoP", &audio(p.decoded_sample_rate, p.decoded_bit_depth))
    } else if native_dsd {
        join(
            pick(locale, "原生 DSD", "Native DSD"),
            &audio(p.dsd_rate.max(p.source_sample_rate), 1),
        )
    } else {
        join(&p.decoded_sample_format, &rate(p.decoded_sample_rate))
    };
    nodes.push(node(
        "decode",
        "core",
        core,
        pick(locale, "解码", "Decode"),
        if decoded.is_empty() {
            pick(locale, "未报告", "Not Reported").into()
        } else {
            decoded
        },
        if !playing {
            Idle
        } else if decoded_changed {
            Adapted
        } else {
            Exact
        },
        vec![if !playing {
            pick(locale, "等待解码器", "Waiting for decoder").into()
        } else if dsd && !dop && !native_dsd {
            pick(locale, "DSD 已转换为 PCM", "DSD converted to PCM").into()
        } else if decoded_changed {
            pick(
                locale,
                "解码时改变了采样率",
                "Sample rate changed during decoding",
            )
            .into()
        } else {
            pick(locale, "采样率与音源一致", "Sample rate matches the source").into()
        }],
    ));
    let active: Vec<_> = graph
        .nodes
        .iter()
        .filter(|n| n.active && !n.bypassed)
        .collect();
    let failed = graph.apply_state.as_deref() == Some("failed")
        || graph.apply_error.as_ref().is_some_and(|e| !e.is_empty());
    let dsp_value = if failed {
        pick(locale, "应用失败", "Apply Failed").into()
    } else if graph.apply_state.as_deref() == Some("pending") {
        pick(locale, "正在应用", "Applying").into()
    } else if active.is_empty() {
        pick(locale, "未处理", "Unprocessed").into()
    } else {
        format!(
            "{} {}",
            active.len(),
            pick(locale, "个处理节点", "processing nodes")
        )
    };
    nodes.push(node(
        "dsp",
        "core",
        core,
        "DSP",
        dsp_value,
        if failed {
            Fault
        } else if !playing {
            Idle
        } else if active.is_empty() {
            Exact
        } else {
            Enhanced
        },
        if let Some(e) = &graph.apply_error {
            vec![e.clone()]
        } else if active.is_empty() {
            vec![
                pick(
                    locale,
                    "没有正在运行的处理节点，声音不被改变",
                    "No processing nodes are running",
                )
                .into(),
            ]
        } else {
            active
                .iter()
                .map(|n| format!("{} · {}", n.id, n.node_type))
                .collect()
        },
    ));
    let stage = &graph.output_stage;
    let resampled = stage.resampled == Some(true);
    nodes.push(node(
        "src",
        "core",
        core,
        pick(locale, "采样率转换", "Sample Rate Conversion"),
        if !playing {
            pick(locale, "待机", "Idle").into()
        } else if resampled {
            format!(
                "{} {}",
                pick(locale, "转换至", "Converted to"),
                rate(stage.actual_sample_rate.unwrap_or(0))
            )
        } else if stage.resampled == Some(false) {
            pick(locale, "保持原采样率", "Original Sample Rate").into()
        } else {
            pick(locale, "未报告", "Not Reported").into()
        },
        if !playing || stage.resampled.is_none() {
            Idle
        } else if resampled {
            Adapted
        } else {
            Exact
        },
        stage
            .effective_resampler
            .as_ref()
            .map(|s| vec![format!("{} {s}", pick(locale, "重采样器", "Resampler"))])
            .unwrap_or_default(),
    ));
    if remote {
        let wire = receiver
            .map(|r| bridge_wire_format_str(r.wire_format))
            .unwrap_or("");
        let r = receiver.map_or(0, |r| r.sample_rate);
        nodes.push(node(
            "transport",
            "network",
            pick(locale, "网络传输", "Network"),
            pick(locale, "加密传输", "Encrypted Transport"),
            if connected {
                join(wire, &rate(r))
            } else {
                pick(locale, "未连接", "Disconnected").into()
            },
            if !connected { Fault } else { ordinary },
            vec![
                pick(
                    locale,
                    "TLS 加密；输出桥不重复应用 Core 的 DSP",
                    "TLS encryption; the output bridge does not repeat Core DSP",
                )
                .into(),
            ],
        ));
    }
    let output_stage = if remote { "bridge" } else { "core" };
    let output_label = if remote {
        format!(
            "{} · {}",
            peer.unwrap_or(pick(locale, "输出桥", "Output Bridge")),
            pick(locale, "输出桥", "Output Bridge")
        )
    } else {
        core.into()
    };
    if let Some(r) = receiver.filter(|_| remote) {
        if let Some(a) = &r.adaptive {
            nodes.push(node(
                "clock",
                output_stage,
                &output_label,
                pick(locale, "时钟适配", "Clock Adaptation"),
                format!(
                    "{}{:+.1} ppm",
                    pick(locale, "修正 ", "Correction "),
                    a.effective_ppm
                ),
                Adapted,
                vec![
                    format!(
                        "{} {}",
                        pick(locale, "待处理输入帧", "Pending input frames"),
                        a.pending_input_frames
                    ),
                    format!(
                        "{} {}",
                        pick(locale, "重采样延迟帧", "Resampler delay frames"),
                        a.resampler_delay_frames
                    ),
                ],
            ));
        }
        let frame_rate = f64::from(r.sample_rate)
            / if matches!(
                r.wire_format,
                BridgeWireFormat::DsdInt8Lsb1
                    | BridgeWireFormat::DsdInt8Msb1
                    | BridgeWireFormat::DsdInt8Ner8
            ) {
                8.
            } else {
                1.
            };
        let ms = if frame_rate > 0. {
            r.buffered_frames as f64 * 1000. / frame_rate
        } else {
            0.
        };
        nodes.push(node(
            "buffer",
            output_stage,
            &output_label,
            pick(locale, "缓冲", "Buffer"),
            format!("{ms:.0} ms"),
            if r.failed {
                Fault
            } else if r.underruns > 0 {
                Enhanced
            } else {
                ordinary
            },
            vec![
                format!(
                    "{} {}",
                    pick(locale, "已出队帧", "Consumed frames"),
                    r.consumed_frames
                ),
                format!("{} {}", pick(locale, "欠载", "Underruns"), r.underruns),
            ],
        ));
    }
    let (out_rate, out_bits, out_channels, backend, name) = if remote {
        receiver
            .map(|r| {
                (
                    r.actual_sample_rate,
                    r.actual_bit_depth,
                    r.actual_channels,
                    r.backend.as_str(),
                    r.device_name.as_str(),
                )
            })
            .unwrap_or((0, 0, 0, "", ""))
    } else {
        (
            p.actual_sample_rate,
            p.actual_bit_depth,
            p.actual_channels,
            p.actual_backend.as_str(),
            p.output_device.as_str(),
        )
    };
    let output_dsd = receiver
        .map(|r| {
            if r.wire_format == BridgeWireFormat::DopInt24Le {
                "dop"
            } else if matches!(
                r.wire_format,
                BridgeWireFormat::DsdInt8Lsb1
                    | BridgeWireFormat::DsdInt8Msb1
                    | BridgeWireFormat::DsdInt8Ner8
            ) {
                "native"
            } else {
                "pcm"
            }
        })
        .unwrap_or(p.dsd_mode.as_str());
    let output_dsd_rate = if remote {
        receiver.map_or(0, |r| {
            if r.wire_format == BridgeWireFormat::DopInt24Le {
                r.actual_sample_rate.saturating_mul(16)
            } else if matches!(
                r.wire_format,
                BridgeWireFormat::DsdInt8Lsb1
                    | BridgeWireFormat::DsdInt8Msb1
                    | BridgeWireFormat::DsdInt8Ner8
            ) {
                r.sample_rate
            } else {
                0
            }
        })
    } else {
        p.actual_dsd_rate
    };
    let changed = if dsd {
        match output_dsd {
            "dop" => out_rate > 0 && out_rate.saturating_mul(16) != p.source_sample_rate,
            "native" => output_dsd_rate > 0 && output_dsd_rate != p.source_sample_rate,
            _ => true,
        }
    } else {
        out_rate > 0 && out_rate != p.source_sample_rate
    };
    let device = if name.is_empty() {
        if backend.is_empty() {
            pick(locale, "未报告", "Not Reported")
        } else {
            backend
        }
    } else {
        name
    };
    nodes.push(node(
        "device",
        output_stage,
        &output_label,
        pick(locale, "输出设备", "Output Device"),
        join(device, &audio(out_rate, out_bits)),
        if remote && !connected {
            Fault
        } else if !playing || out_rate == 0 {
            Idle
        } else if changed {
            Adapted
        } else {
            Exact
        },
        vec![
            backend.to_string(),
            format!("{} {}", out_channels, pick(locale, "声道", "channels")),
            pick(
                locale,
                "驱动回报的格式；DAC 内部处理未知",
                "Driver-reported format; internal DAC processing is unknown",
            )
            .into(),
        ],
    ));
    let tone = if nodes.iter().any(|n| n.tone == Fault) {
        Fault
    } else if nodes.iter().all(|n| n.tone == Idle) {
        Idle
    } else if nodes.iter().any(|n| n.tone == Enhanced) {
        Enhanced
    } else if nodes.iter().any(|n| n.tone == Adapted) {
        Adapted
    } else {
        Exact
    };
    let verdict = match tone {
        Fault => pick(locale, "链路中断", "Signal Interrupted"),
        Idle => pick(locale, "待机", "Idle"),
        Enhanced => pick(locale, "已处理", "Processed"),
        Adapted => pick(locale, "已转换", "Adapted"),
        Exact => pick(locale, "原样输出", "Original Output"),
    };
    let facts = json!({"source":{"sampleRate":source_rate,"bitDepth":source_bits,"channels":p.source_channels,"codec":codec,"isDsd":p.is_dsd},"decoded":{"sampleRate":p.decoded_sample_rate,"bitDepth":p.decoded_bit_depth,"channels":p.decoded_channels,"format":p.decoded_sample_format,"dsdMode":p.dsd_mode,"dsdRate":p.dsd_rate},"dsp":graph,"transport":{"kind":if remote{"tls-pcm"}else{"local"},"sampleRate":receiver.map_or(p.actual_sample_rate,|r|r.sample_rate),"channels":receiver.map_or(p.actual_channels,|r|r.channels),"format":receiver.map(|r|bridge_wire_format_str(r.wire_format)).unwrap_or(""),"connected":connected},"receiver":receiver,"timing":null,"output":{"backend":backend,"sampleRate":out_rate,"bitDepth":out_bits,"channels":out_channels,"deviceName":name,"dsdMode":output_dsd,"dsdRate":output_dsd_rate},"hardware":null});
    ZoneSignalPathSnapshot {
        zone_id: id.into(),
        owner_name: owner.into(),
        verdict_label: verdict.into(),
        verdict_tone: tone,
        nodes,
        facts,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn zone_signal_uses_native_decoder_src_and_receiver_observations() {
        let native = Native {
            playback: tae::PlaybackInfo {
                source_sample_rate: 96000,
                source_bit_depth: 24,
                decoded_sample_rate: 96000,
                decoded_sample_format: "float32".into(),
                ..Default::default()
            },
            graph: tae::types::DspGraphStatus {
                output_stage: tae::types::OutputStageStatus {
                    resampled: Some(true),
                    actual_sample_rate: Some(48000),
                    effective_resampler: Some("soxr".into()),
                    ..Default::default()
                },
                ..Default::default()
            },
        };
        let receiver = BridgeReceiverFacts {
            sample_rate: 48000,
            channels: 2,
            buffered_frames: 480,
            consumed_frames: 24000,
            actual_sample_rate: 48000,
            actual_bit_depth: 24,
            actual_channels: 2,
            device_name: "Room".into(),
            adaptive: Some(twilight_bridge::BridgeAdaptiveFacts {
                effective_ppm: 1.25,
                ..Default::default()
            }),
            ..Default::default()
        };
        let path = project(
            "zone",
            "Room",
            true,
            true,
            Some(&native),
            Some(&receiver),
            Some("Room"),
            None,
            AppLocale::EnUs,
        );
        assert_eq!(
            path.nodes.iter().map(|n| n.id.as_str()).collect::<Vec<_>>(),
            vec![
                "source",
                "decode",
                "dsp",
                "src",
                "transport",
                "clock",
                "buffer",
                "device"
            ]
        );
        assert!(
            path.nodes
                .iter()
                .find(|n| n.id == "src")
                .unwrap()
                .value
                .contains("48 kHz")
        );
        assert_eq!(
            path.nodes.iter().find(|n| n.id == "buffer").unwrap().value,
            "10 ms"
        );
        assert_eq!(path.facts["decoded"]["sampleRate"], 96000);
        let idle = project(
            "local",
            "Local",
            false,
            true,
            None,
            None,
            None,
            None,
            AppLocale::EnUs,
        );
        assert_eq!(idle.verdict_tone, ZoneSignalTone::Idle);
        assert!(!idle.nodes.iter().any(|n| n.value.contains("48 kHz")));
        assert_eq!(idle.facts["output"]["sampleRate"], 0);
    }
}
