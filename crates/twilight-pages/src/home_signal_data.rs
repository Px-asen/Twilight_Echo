//! Presentation of the active native DSP graph. Configuration and execution are deliberately distinct.
use serde::{Deserialize, Serialize};
use serde_json::Value as V;
use twilight_ui::{UiLocale, l};
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct RouteNode {
    pub id: String,
    pub name: String,
    pub short: String,
    pub state: String,
    pub label: String,
    pub detail: String,
    pub compact: bool,
    pub avg: String,
    pub peak: String,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct SignalSnapshot {
    pub scene: String,
    pub source: String,
    pub source_full: String,
    pub output: String,
    pub output_full: String,
    pub device: String,
    pub status: String,
    pub compile: String,
    pub active: usize,
    pub engine: bool,
    pub processing: bool,
    pub nodes: Vec<RouteNode>,
    pub metrics: Vec<(String, String)>,
    pub error: String,
}
fn text<'a>(v: &'a V, k: &str, fallback: &'a str) -> &'a str {
    v[k].as_str().filter(|v| !v.is_empty()).unwrap_or(fallback)
}
fn num(v: &V, k: &str, d: f64) -> f64 {
    v[k].as_f64().filter(|n| n.is_finite()).unwrap_or(d)
}
fn yes(v: &V, k: &str) -> bool {
    v[k].as_bool().unwrap_or(false)
}
fn rate(n: f64) -> String {
    if n <= 0. {
        "-".into()
    } else if n % 1000. == 0. {
        format!("{:.0} kHz", n / 1000.)
    } else {
        format!("{:.1} kHz", n / 1000.)
    }
}
fn channels(n: f64) -> String {
    match n as i64 {
        0 => "-".into(),
        1 => "Mono".into(),
        2 => "Stereo".into(),
        6 => "5.1".into(),
        8 => "7.1".into(),
        v => format!("{v} ch"),
    }
}
fn metric(v: &V, k: &str, digits: usize, u: &str) -> String {
    v[k].as_f64()
        .filter(|n| n.is_finite())
        .map(|n| format!("{n:.digits$}{u}"))
        .unwrap_or_else(|| "-".into())
}
fn names(t: &str, locale: UiLocale) -> (&str, &str) {
    match t {
        "replayGain" => ("ReplayGain", l(locale, "增益", "Gain")),
        "equalizer" => (l(locale, "参数均衡器", "Parametric EQ"), "EQ"),
        "dynamicEqualizer" => (l(locale, "动态均衡器", "Dynamic EQ"), "Dyn EQ"),
        "convolver" => (l(locale, "卷积校正", "Convolver"), l(locale, "卷积", "IR")),
        "crossfeed" => (l(locale, "交叉馈送", "Crossfeed"), "Crossfeed"),
        "channelMatrix" => (
            l(locale, "声道矩阵", "Channel Matrix"),
            l(locale, "矩阵", "Matrix"),
        ),
        "channelStrip" => (
            l(locale, "声道校准", "Channel Strip"),
            l(locale, "声道", "Ch"),
        ),
        "bassManagement" => (
            l(locale, "低频管理", "Bass Mgmt"),
            l(locale, "分频", "Xover"),
        ),
        "gate" => (l(locale, "噪声门", "Noise Gate"), "Gate"),
        "compressor" => (l(locale, "压缩器", "Compressor"), "Comp"),
        "multibandCompressor" => (l(locale, "多段压缩", "Multiband Comp"), "Multi"),
        "stereoField" => (l(locale, "立体声场", "Stereo Field"), "Stereo"),
        "loudnessContour" => (l(locale, "响度轮廓", "Loudness Contour"), "Loudness"),
        "truePeakLimiter" => (l(locale, "真峰值限幅", "True Peak Limiter"), "Limiter"),
        "nativePlugin" => (l(locale, "原生 DSP 插件", "Native DSP"), "Native"),
        "vst3Plugin" => (l(locale, "VST3 效果器", "VST3 Effect"), "VST3"),
        "meter" => (l(locale, "R128 计量", "R128 Meter"), "Meter"),
        _ => (t, t),
    }
}
fn param(s: &str, locale: UiLocale) -> &str {
    match s {
        "off" => l(locale, "关闭", "Off"),
        "track" => l(locale, "单曲增益", "Track Gain"),
        "album" => l(locale, "专辑增益", "Album Gain"),
        "loudnorm" => l(locale, "R128 响度", "R128 Loudness"),
        "graphic" => l(locale, "图形", "Graphic"),
        "parametric" => l(locale, "参数", "Parametric"),
        "custom" => l(locale, "自定义", "Custom"),
        "bauer" => l(locale, "Bauer（BS2B）", "Bauer (BS2B)"),
        "bs2b" => "BS2B",
        "meier" => l(locale, "Meier（BS2B 预设）", "Meier (BS2B Preset)"),
        "mono" => l(locale, "单声道", "Mono"),
        "stereo" => l(locale, "立体声", "Stereo"),
        _ => s,
    }
}
fn detail(n: &V, t: &str, locale: UiLocale) -> String {
    let p = &n["params"];
    let bands = p["bands"].as_array().map_or(0, Vec::len);
    match t {
        "replayGain" => format!(
            "{} · {:.1} dB",
            param(text(p, "mode", "track"), locale),
            num(p, "preampDb", 0.)
        ),
        "equalizer" => {
            if locale.is_en() {
                format!(
                    "{bands} bands · {}",
                    param(text(p, "mode", "parametric"), locale)
                )
            } else {
                format!(
                    "{bands} 段 · {}",
                    param(text(p, "mode", "parametric"), locale)
                )
            }
        }
        "dynamicEqualizer" => {
            if locale.is_en() {
                format!("{bands} dynamic bands")
            } else {
                format!("{bands} 个动态频段")
            }
        }
        "convolver"
            if p["impulseResponseAssetId"].as_str().is_some()
                || !text(p, "impulseResponsePath", "").is_empty() =>
        {
            if locale.is_en() {
                format!("IR · Wet {:.0}%", num(p, "wet", 1.) * 100.)
            } else {
                format!("IR · 湿声 {:.0}%", num(p, "wet", 1.) * 100.)
            }
        }
        "convolver" => l(locale, "未选择 IR", "No IR selected").into(),
        "crossfeed" => format!(
            "{} · {:.0}%",
            param(text(p, "algorithm", "custom"), locale),
            num(p, "strength", 0.35) * 100.
        ),
        "channelMatrix" | "channelStrip" => param(text(p, "layout", "stereo"), locale).into(),
        "bassManagement" => format!("{:.0} Hz · LR4", num(p, "crossoverHz", 80.)),
        "gate" => format!("{:.1} dB", num(p, "thresholdDb", -60.)),
        "compressor" => format!(
            "{:.1} dB · {:.1}:1",
            num(p, "thresholdDb", -18.),
            num(p, "ratio", 2.)
        ),
        "multibandCompressor" => {
            let n = bands.max(2);
            if locale.is_en() {
                format!("{n} bands")
            } else {
                format!("{n} 段")
            }
        }
        "stereoField" => {
            if locale.is_en() {
                format!("Width {:.2}", num(p, "width", 1.))
            } else {
                format!("宽度 {:.2}", num(p, "width", 1.))
            }
        }
        "loudnessContour" => {
            if locale.is_en() {
                format!("Amount {:.1}", num(p, "amount", 0.))
            } else {
                format!("强度 {:.1}", num(p, "amount", 0.))
            }
        }
        "truePeakLimiter" => format!("{:.1} dBTP", num(p, "ceilingDb", -0.1)),
        "nativePlugin" => text(n, "pluginId", "ABI v2").into(),
        "vst3Plugin" => text(
            &n["vst3"],
            "catalogId",
            l(locale, "未选择插件", "No plugin selected"),
        )
        .into(),
        "meter" => l(locale, "EBU R128 · 真峰值", "EBU R128 · True Peak").into(),
        _ => "-".into(),
    }
}
fn stage(
    id: &str,
    name: &str,
    short: &str,
    state: &str,
    status: &str,
    detail: String,
    compact: bool,
    raw: &V,
) -> RouteNode {
    RouteNode {
        id: id.into(),
        name: name.into(),
        short: short.into(),
        state: state.into(),
        label: status.into(),
        detail,
        compact,
        avg: metric(raw, "averageProcessMs", 3, " ms"),
        peak: metric(raw, "maxProcessMs", 3, " ms"),
    }
}
impl SignalSnapshot {
    pub fn from_native(w: &V) -> Self {
        Self::from_native_for(w, UiLocale::ZhCn)
    }

    pub fn from_native_for(w: &V, locale: UiLocale) -> Self {
        let graph = &w["graph"];
        let st = &w["status"];
        let p = &w["playback"];
        let out = &p["outputInfo"];
        let output = &st["outputStage"];
        let cfg = &graph["outputStage"];
        let raw = st["nodes"].as_array().map(Vec::as_slice).unwrap_or(&[]);
        let mut nodes = Vec::new();
        for n in graph["nodes"].as_array().into_iter().flatten() {
            let id = text(n, "id", "");
            let kind = text(n, "type", "");
            let (label, short) = names(kind, locale);
            let r = raw
                .iter()
                .find(|v| text(v, "id", "") == id)
                .or_else(|| raw.iter().find(|v| text(v, "type", "") == kind))
                .unwrap_or(&V::Null);
            let (state, status) = if !yes(n, "enabled") {
                ("disabled", l(locale, "已关闭", "Disabled"))
            } else if st["compileState"] == "failed" || st["applyState"] == "failed" {
                ("error", l(locale, "图编译失败", "Compile Failed"))
            } else if st["applyState"] == "pending" {
                ("ready", l(locale, "等待应用", "Pending"))
            } else if yes(r, "bypassed") {
                (
                    "bypassed",
                    text(r, "bypassReason", l(locale, "旁路", "Bypassed")),
                )
            } else if yes(r, "active") {
                ("active", l(locale, "实时运行", "Active"))
            } else {
                ("ready", l(locale, "已就绪", "Ready"))
            };
            nodes.push(stage(
                id,
                label,
                short,
                state,
                status,
                r["format"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .map(String::from)
                    .unwrap_or_else(|| detail(n, kind, locale)),
                yes(n, "enabled"),
                r,
            ));
        }
        // The source panel describes the file; the output rack receives decoded PCM.
        let src = num(p, "sourceSampleRate", 0.);
        let decoded = num(p, "decodedSampleRate", 0.);
        let rack_input = if decoded > 0. { decoded } else { src };
        let dst = num(out, "actualSampleRate", 0.);
        let src_codec = text(p, "codec", "").to_uppercase();
        let actual = num(output, "actualSampleRate", 0.);
        let actual = if actual > 0. {
            actual
        } else if dst > 0. {
            dst
        } else {
            num(p, "actualSampleRate", 0.)
        };
        let live = p["state"] == "playing";
        let eff = text(output, "effectiveResampler", "");
        let resampling = matches!(eff, "swr" | "soxr") && output["resampled"] == true;
        let known = resampling || (eff == "none" && output["resampled"] == false);
        let target = cfg["targetSampleRate"]
            .as_f64()
            .map(rate)
            .unwrap_or_else(|| {
                if actual > 0. {
                    rate(actual)
                } else {
                    l(locale, "跟随设备", "Follow Device").into()
                }
            });
        let quality = |q: &str| match q {
            "native" => "Native",
            "high" => "High",
            "ultra" => "Ultra",
            "soxrHq" => "SoX HQ",
            "soxrVhq" => "SoX VHQ",
            _ => l(locale, "未验证", "Unverified"),
        };
        let req_q = quality(text(cfg, "resamplerQuality", "native"));
        let request = if locale.is_en() {
            format!("Requested {req_q}")
        } else {
            format!("请求 {req_q}")
        };
        let resampler = if known && !resampling {
            if locale.is_en() {
                format!("{request} · Not resampled in engine (device/OS may still convert)")
            } else {
                format!("{request} · 本引擎未重采样（设备或系统仍可能转换）")
            }
        } else if resampling && output["effectiveResamplerQuality"].is_string() {
            let eff_name = if eff == "soxr" { "SoX" } else { "SWR" };
            let eff_q =
                quality(text(output, "effectiveResamplerQuality", "")).trim_start_matches("SoX ");
            if locale.is_en() {
                format!(
                    "{request} · Actual {eff_name} {eff_q}{}",
                    if yes(output, "effectiveResamplerFallback") {
                        " (SoX unavailable, fell back)"
                    } else {
                        ""
                    }
                )
            } else {
                format!(
                    "{request} · 实际 {eff_name} {eff_q}{}",
                    if yes(output, "effectiveResamplerFallback") {
                        "（SoX 不可用，已回退）"
                    } else {
                        ""
                    }
                )
            }
        } else if locale.is_en() {
            format!("{request} · Actual SRC unverified")
        } else {
            format!("{request} · 实际 SRC 未验证")
        };
        let format = if rack_input > 0. && actual > 0. {
            format!("{} → {}", rate(rack_input), rate(actual))
        } else {
            target
        };
        // Output stages only exist when the native graph/config is present.
        if graph.is_object() {
            nodes.push(stage(
                "output-resampler",
                l(locale, "采样率转换", "Sample Rate Converter"),
                "SRC",
                if resampling {
                    "active"
                } else if known {
                    "bypassed"
                } else {
                    "ready"
                },
                if resampling {
                    l(locale, "实时转换", "Resampling")
                } else if known {
                    l(locale, "SRC 旁路", "SRC Bypassed")
                } else {
                    l(locale, "SRC 未验证", "SRC Unverified")
                },
                format!("{resampler} · {format}"),
                resampling,
                &V::Null,
            ));
            let d = text(cfg, "dither", "off");
            for (id, name, short, on, ds) in [
                (
                    "output-dither",
                    l(locale, "整数输出抖动", "Integer Output Dither"),
                    "Dither",
                    d != "off",
                    match d {
                        "off" => l(locale, "关闭", "Off"),
                        "tpdf" => "TPDF",
                        "highpassTpdf" => l(locale, "高通 TPDF", "Highpass TPDF"),
                        "noiseShaped" => l(locale, "二阶噪声整形", "2nd-Order Noise Shaping"),
                        _ => d,
                    },
                ),
                (
                    "output-safety-clamp",
                    l(locale, "终端输出保护", "Output Safety Clamp"),
                    l(locale, "保护", "Clamp"),
                    yes(cfg, "safetyClamp"),
                    if yes(cfg, "safetyClamp") {
                        l(locale, "数值安全钳制", "Safety Clamping")
                    } else {
                        l(locale, "关闭", "Off")
                    },
                ),
            ] {
                nodes.push(stage(
                    id,
                    name,
                    short,
                    if !on {
                        "disabled"
                    } else if live {
                        "active"
                    } else {
                        "ready"
                    },
                    if !on {
                        l(locale, "已关闭", "Disabled")
                    } else if live {
                        l(locale, "实时运行", "Active")
                    } else {
                        l(locale, "已就绪", "Ready")
                    },
                    ds.into(),
                    on,
                    &V::Null,
                ));
            }
        }
        let active = nodes.iter().filter(|r| r.state == "active").count();
        let engine = yes(w, "dspEnabled")
            || graph["nodes"]
                .as_array()
                .is_some_and(|r| r.iter().any(|n| yes(n, "enabled")))
            || cfg["targetSampleRate"].is_number()
            || text(cfg, "resamplerQuality", "native") != "native"
            || text(cfg, "dither", "off") != "off";
        let processing = yes(p, "dspActive") || active > 0 || yes(output, "active");
        let status = if st["applyState"] == "failed" {
            l(locale, "DSP 图应用失败", "DSP Graph Apply Failed")
        } else if st["applyState"] == "pending" {
            l(locale, "DSP 图等待应用", "DSP Graph Pending")
        } else if st["compileState"] == "failed" {
            l(locale, "DSP 图编译失败", "DSP Graph Compile Failed")
        } else if w["current"].is_null() {
            l(locale, "等待播放源", "Waiting for Source")
        } else if processing {
            l(locale, "实时线路运行中", "Live Chain Active")
        } else if !engine {
            l(locale, "透明直通", "Bit-Transparent Passthrough")
        } else {
            l(locale, "DSP 线路已就绪", "DSP Chain Ready")
        };
        let depth = |n: f64| {
            if n > 0. {
                Some(format!("{n:.0} bit"))
            } else {
                None
            }
        };
        let parts = |p: Vec<Option<String>>| {
            p.into_iter()
                .flatten()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" · ")
        };
        let sr = num(st, "latencySampleRate", 0.);
        let lr = if sr > 0. {
            sr
        } else if dst > 0. {
            dst
        } else {
            src
        };
        let tr = if dst > 0. { dst } else { src };
        let ms = |frames: f64, r: f64| if r > 0. { 1000. * frames / r } else { 0. };
        let meter = &st["meter"];
        let mut metrics = vec![
            (
                l(locale, "总延迟", "Total Latency").into(),
                format!("{:.2} ms", ms(num(st, "totalLatencyFrames", 0.), lr)),
            ),
            (
                l(locale, "尾音", "Tail").into(),
                format!("{:.1} ms", ms(num(st, "totalTailFrames", 0.), tr)),
            ),
            (
                l(locale, "CPU 平均", "CPU Avg").into(),
                format!(
                    "{:.3} ms",
                    raw.iter()
                        .map(|v| num(v, "averageProcessMs", num(v, "lastProcessMs", 0.)))
                        .fold(0., |total, n| total + n)
                ),
            ),
            (
                l(locale, "CPU 峰值", "CPU Peak").into(),
                format!(
                    "{:.3} ms",
                    raw.iter()
                        .map(|v| num(v, "maxProcessMs", num(v, "lastProcessMs", 0.)))
                        .fold(0., f64::max)
                ),
            ),
            (
                "Overrun".into(),
                format!(
                    "{:.0}",
                    raw.iter()
                        .map(|v| num(v, "overrunCount", 0.))
                        .fold(0., |total, n| total + n)
                ),
            ),
            (
                l(locale, "削波", "Clips").into(),
                format!("{:.0}", num(meter, "clipCount", 0.)),
            ),
        ];
        for (k, n, d, u) in [
            ("Momentary", "momentaryLufs", 1, " LUFS"),
            ("Short-term", "shortTermLufs", 1, " LUFS"),
            ("Integrated", "integratedLufs", 1, " LUFS"),
            ("True Peak", "truePeakDb", 2, " dBTP"),
            ("LRA", "loudnessRangeLu", 1, " LU"),
            (l(locale, "相关度", "Correlation"), "correlation", 3, ""),
        ] {
            metrics.push((k.into(), metric(meter, n, d, u)));
        }
        let compile = match text(st, "compileState", "") {
            "ready" => l(locale, "已编译", "Compiled"),
            "compiling" => l(locale, "编译中", "Compiling"),
            "failed" => l(locale, "编译失败", "Compile Failed"),
            "bypassed" => l(locale, "全局旁路", "Bypassed"),
            _ => l(locale, "等待状态", "Waiting"),
        };
        let device = if out.is_object() {
            parts(vec![
                Some(text(out, "actualBackend", text(out, "backend", "")).to_uppercase()),
                Some(text(out, "accessMode", "").into()),
                Some(
                    text(
                        out,
                        "actualDeviceName",
                        text(out, "deviceName", l(locale, "默认设备", "Default Device")),
                    )
                    .into(),
                ),
            ])
        } else {
            l(locale, "音频后端待命", "Audio Backend Idle").into()
        };
        Self {
            scene: text(w, "scene", l(locale, "默认 DSP 场景", "Default DSP Scene")).into(),
            source: if src > 0. {
                format!("{} {}", src_codec, rate(src)).trim().into()
            } else {
                text(w, "trackFormat", l(locale, "未在播放", "Idle")).to_uppercase()
            },
            source_full: if !p.is_object() || p["state"] == "stopped" {
                l(locale, "当前没有活动播放源", "No active playback source").into()
            } else {
                parts(vec![
                    Some(src_codec),
                    Some(rate(src)),
                    depth(num(p, "sourceBitDepth", 0.)),
                    Some(channels(num(
                        p,
                        "sourceChannels",
                        num(p, "decodedChannels", 0.),
                    ))),
                ])
            },
            output: if dst > 0. {
                parts(vec![depth(num(out, "actualBitDepth", 0.)), Some(rate(dst))])
            } else {
                l(locale, "等待输出", "Waiting").into()
            },
            output_full: if dst > 0. {
                parts(vec![
                    Some(text(out, "actualOutputFormat", "PCM").into()),
                    Some(rate(dst)),
                    depth(num(out, "actualBitDepth", 0.)),
                    Some(channels(num(out, "actualChannels", 0.))),
                ])
            } else {
                l(
                    locale,
                    "等待音频后端建立输出线路",
                    "Waiting for audio backend to open output path",
                )
                .into()
            },
            device,
            status: status.into(),
            compile: compile.into(),
            active,
            engine,
            processing,
            nodes,
            metrics,
            error: [
                text(w, "error", ""),
                text(st, "compileError", ""),
                text(st, "applyError", ""),
            ]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" · "),
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn dsd_file_rate_is_not_the_input_rate_of_the_pcm_rack() {
        let mut wire = json!({"graph":{"nodes":[],"outputStage":{"resamplerQuality":"native"}},"status":{"nodes":[],"outputStage":{"resampled":true,"effectiveResampler":"swr","effectiveResamplerQuality":"native","actualSampleRate":48000}},"playback":{"state":"playing","codec":"dsd_msbf","sourceSampleRate":2822400,"decodedSampleRate":48000,"sourceChannels":2,"sourceBitDepth":1,"outputInfo":{"actualSampleRate":48000}}});
        let s = SignalSnapshot::from_native(&wire);
        assert_eq!(s.source_full, "DSD_MSBF · 2822.4 kHz · 1 bit · Stereo");
        assert!(s.nodes[0].detail.ends_with("48 kHz → 48 kHz"));
        assert_eq!(s.metrics[2].1, "0.000 ms");
        assert_eq!(s.metrics[4].1, "0");
        wire["playback"]["decodedSampleRate"] = json!(0);
        assert!(
            SignalSnapshot::from_native(&wire).nodes[0]
                .detail
                .ends_with("2822.4 kHz → 48 kHz")
        );
    }
    #[test]
    fn real_status_outranks_the_request_and_telemetry_is_not_guessed() {
        let mut wire = json!({"current":"song","graph":{"enabled":true,"nodes":[{"type":"crossfeed","id":"ear","enabled":true,"params":{"algorithm":"meier","strength":0.42}},{"type":"equalizer","id":"off","enabled":false,"params":{}}],"outputStage":{"resamplerQuality":"soxrVhq","dither":"tpdf","safetyClamp":true}},"status":{"applyState":"ready","compileState":"ready","totalLatencyFrames":480,"latencySampleRate":48000,"totalTailFrames":96,"nodes":[{"id":"ear","type":"crossfeed","active":true,"averageProcessMs":0.02,"maxProcessMs":0.05,"overrunCount":2}],"outputStage":{"resampled":false,"effectiveResampler":"none","actualSampleRate":48000}},"playback":{"state":"playing","codec":"pcm_s16le","sourceSampleRate":44100,"sourceChannels":2,"sourceBitDepth":16,"outputInfo":{"actualBackend":"bridge-pcm","actualSampleRate":48000,"actualChannels":2,"actualBitDepth":24}}});
        let s = SignalSnapshot::from_native(&wire);
        assert_eq!(s.active, 3);
        assert_eq!(s.nodes[0].label, "实时运行");
        assert_eq!(s.nodes[1].label, "已关闭");
        assert!(!s.nodes[2].compact);
        assert!(s.nodes[2].detail.contains("本引擎未重采样"));
        assert_eq!(s.output, "24 bit · 48 kHz");
        assert_eq!(s.metrics[0].1, "10.00 ms");
        assert_eq!(s.metrics[1].1, "2.0 ms");
        assert_eq!(s.metrics[2].1, "0.020 ms");
        assert_eq!(s.metrics[6].1, "-");
        wire["status"]["applyState"] = json!("pending");
        wire["status"]["outputStage"]["resampled"] = json!(true);
        let s = SignalSnapshot::from_native(&wire);
        assert_eq!(s.nodes[0].state, "ready");
        assert_eq!(s.nodes[2].label, "SRC 未验证");
        wire["status"]["applyState"] = json!("failed");
        wire["status"]["applyError"] = json!("native rejected an invalid layout");
        let s = SignalSnapshot::from_native(&wire);
        assert_eq!(s.nodes[0].state, "error");
        assert_eq!(s.status, "DSP 图应用失败");
        assert!(s.error.contains("invalid layout"));
    }
}
