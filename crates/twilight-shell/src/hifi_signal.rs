//! The signal deck separates stored intent, decoder evidence and driver evidence.
#[cfg(test)]
mod tests;
mod view;
use crate::view_model::{HifiPanelState, HifiStatusChip, HifiStatusTone as Tone};
use serde::{Deserialize, Serialize};
use twilight_core::{
    i18n::{AppLocale, has_message, translate, translate_with},
    tae::types::{AudioProcessingSettings, OutputStageStatus, PlaybackInfo},
};
pub(crate) use view::Console;

/// The deck and settings panel must agree even with an older driver or unknown code.
pub fn signal_reason(locale: AppLocale, code: &str, raw: &str, capability: &str) -> [String; 4] {
    let en = locale == AppLocale::EnUs;
    let details = twilight_core::twilight_plugins::redact_sensitive_text(
        &if raw.is_empty() || raw == capability { capability.into() }
        else if capability.is_empty() { raw.into() } else { format!("{raw}\n{capability}") }
    );
    let fallback = if raw.contains("Lossless PCM decoded through non-identical PCM format")
        || capability.contains("Lossless PCM decoded through non-identical PCM format") {
        "integer_passthrough_unavailable"
    } else { code };
    let code = fallback;
    let msg = |part: &str| {
        if let Some(node) = code.strip_prefix("dsp_node_") {
            let name_key = format!("audio.dspNode.{node}");
            let name = if has_message(&name_key) {
                translate(locale, &name_key)
            } else {
                return String::new();
            };
            return translate_with(
                locale,
                &format!("audio.reason.dsp_node.{part}"),
                &[("node", name.into())].into(),
            );
        }
        let k = format!("audio.reason.{code}.{part}");
        if has_message(&k) {
            translate(locale, &k)
        } else {
            String::new()
        }
    };

    let label = msg("label");
    if label.is_empty() {
        if code.is_empty() && details.is_empty() { return Default::default(); }
        return if en {
            ["Bit-perfect output not confirmed".into(),
             "Playback can continue. The output may differ from the source.".into(),
             "Check the device format, effects and exclusive mode.".into(), details]
        } else {
            ["无法确认比特完美输出".into(),
             "可以继续播放，输出信号可能与音源不同。".into(),
             "如需原样输出，请检查设备格式、音效和独占模式。".into(), details]
        };
    }
    [label, msg("explain"), msg("fix"), details]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Switch {
    Exclusive,
    Gapless,
    ClipGuard,
    Dsp,
}
#[derive(Clone, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Readout {
    pub present: bool,
    pub source_exact: bool,
    pub output_perfect: bool,
    pub output_capable: bool,
    pub exclusive_available: bool,
    pub capabilities_loaded: bool,
    pub exclusive: bool,
    pub gapless: bool,
    pub clip_guard: bool,
    pub dsp: bool,
    pub engaged: bool,
    #[serde(default)]
    pub eq_active: bool,
    #[serde(default)]
    pub dsd_passthrough: bool,
    pub preload: bool,
    pub gapless_reason: String,
    pub gapless_status: String,
    pub out_node: String,
    pub reason_code: String,
    pub reason: String,
    pub explanation: String,
    pub fix: String,
    pub raw: String,
    pub diagnostics: String,
    pub dsd: String,
    pub device_channels: u32,
    pub pending: bool,
    pub error: String,
}
fn first<'a>(values: &[&'a str]) -> &'a str {
    values.iter().copied().find(|s| !s.is_empty()).unwrap_or("")
}
fn backend(id: &str) -> &str {
    match id {
        "wasapi" | "wasapi-shared" => "WASAPI Shared",
        "wasapi-exclusive" => "WASAPI Exclusive",
        "asio" => "ASIO",
        "coreaudio" => "CoreAudio",
        "coreaudio-exclusive" => "CoreAudio Hog",
        "alsa" => "ALSA",
        s => s,
    }
}
fn pcm(fmt: &str, b: u32, ch: u32) -> String {
    let k = fmt.to_ascii_lowercase();
    let mut fields = vec![];
    let name = if matches!(k.as_str(), "f32" | "float" | "float32" | "flt" | "fltp") {
        "float32"
    } else if ["s24", "int24", "s32p24"].iter().any(|s| k.starts_with(s)) {
        "int24"
    } else if ["s16", "int16"].iter().any(|s| k.starts_with(s)) {
        "int16"
    } else if ["s32", "int32"].iter().any(|s| k.starts_with(s)) {
        "int32"
    } else {
        fmt
    };
    if !name.is_empty() {
        fields.push(name.to_string())
    } else if b > 0 {
        fields.push(format!("{b}bit"))
    }
    if ch > 0 {
        fields.push(format!("{ch}ch"))
    }
    if fields.is_empty() {
        "PCM".into()
    } else {
        fields.join(" ")
    }
}
fn qlabel(q: &str) -> &str {
    match q {
        "high" => "High",
        "ultra" => "Ultra",
        "soxrHq" => "SoX HQ",
        "soxrVhq" => "SoX VHQ",
        _ => "Native",
    }
}
pub fn resampler(q: &str, stage: Option<&OutputStageStatus>) -> String {
    resampler_for(AppLocale::ZhCn, q, stage)
}

pub fn resampler_for(locale: AppLocale, q: &str, stage: Option<&OutputStageStatus>) -> String {
    let is_en = locale == AppLocale::EnUs;
    let request = if is_en {
        format!("Requested {}", qlabel(q))
    } else {
        format!("请求 {}", qlabel(q))
    };
    let unknown = || {
        if is_en {
            format!("{request} · Actual SRC unverified")
        } else {
            format!("{request} · 实际 SRC 未验证")
        }
    };
    let Some(s) = stage else { return unknown() };
    match (
        s.effective_resampler.as_deref(),
        s.resampled,
        s.effective_resampler_quality.as_deref(),
    ) {
        (Some("none"), Some(false), _) => {
            if is_en {
                format!("{request} · No engine resampling (device/OS may still convert)")
            } else {
                format!("{request} · 本引擎未重采样（设备或系统仍可能转换）")
            }
        }
        (Some(engine @ ("soxr" | "swr")), Some(true), Some(quality)) => {
            let eng = if engine == "soxr" { "SoX" } else { "SWR" };
            let qual = qlabel(quality).trim_start_matches("SoX ");
            let fallback = if s.effective_resampler_fallback {
                if is_en {
                    " (SoX unavailable, fell back)"
                } else {
                    "（SoX 不可用，已回退）"
                }
            } else {
                ""
            };
            if is_en {
                format!("{request} · Actual {eng} {qual}{fallback}")
            } else {
                format!("{request} · 实际 {eng} {qual}{fallback}")
            }
        }
        _ => unknown(),
    }
}
fn gapless(
    locale: AppLocale,
    enabled: bool,
    active: bool,
    preload: bool,
    blocked: &str,
) -> String {
    let is_en = locale == AppLocale::EnUs;
    if !enabled {
        return if is_en {
            "Gapless is off"
        } else {
            "Gapless 已关闭"
        }
        .into();
    }
    match blocked {
        "disabled" => {
            if is_en {
                "Gapless is off"
            } else {
                "Gapless 已关闭"
            }
        }
        "dsd_path" => {
            if is_en {
                "DSD / DoP path does not support gapless preload"
            } else {
                "DSD / DoP 路径不支持 gapless preload"
            }
        }
        "typed_passthrough" => {
            if is_en {
                "Typed PCM passthrough disables gapless"
            } else {
                "Typed PCM passthrough 路径关闭 gapless"
            }
        }
        "crossfade" => {
            if is_en {
                "Crossfade disables true gapless"
            } else {
                "Crossfade 关闭 true gapless"
            }
        }
        "format_mismatch" => {
            if is_en {
                "Adjacent track formats differ; cannot promote"
            } else {
                "相邻曲目格式不匹配，无法 promote"
            }
        }
        "" if active && preload => {
            if is_en {
                "Preload Ready: next track pre-decoded"
            } else {
                "Preload Ready：下一首已预解码"
            }
        }
        "" if active => {
            if is_en {
                "Gapless Active: preload path ready"
            } else {
                "Gapless Active：预加载路径已就绪"
            }
        }
        "" => {
            if is_en {
                "Gapless intent enabled"
            } else {
                "Gapless 意图已开启"
            }
        }
        x => {
            return if is_en {
                format!("Gapless Blocked: {x}")
            } else {
                format!("Gapless Blocked：{x}")
            };
        }
    }
    .into()
}
fn rate(hz: u32) -> String {
    format!("{}kHz", (hz as f64 / 100.).round() / 10.)
}
impl HifiPanelState {
    pub fn project_signal(
        &mut self,
        info: &PlaybackInfo,
        format: &str,
        processing: &AudioProcessingSettings,
        exclusive: bool,
        locale: AppLocale,
        stage: Option<&OutputStageStatus>,
        requested_quality: &str,
    ) {
        let o = &info.output_info;
        let code = first(&[&o.perfect_reason_code, &info.perfect_reason_code]);
        let raw = first(&[&o.perfect_reason, &info.perfect_reason]).trim();
        let is_en = locale == AppLocale::EnUs;
        let sdm = o.dsd_conversion == "pcm-to-dsd" && o.actual_dsd_rate > 0;
        let sdm_fallback = o.dsd_conversion == "pcm-fallback" && !o.is_dsd && !info.is_dsd;
        let transport = if o.dsd_mode == "dop" { "DoP" } else { "Native" };
        let perfect = o.source_exact && o.output_perfect;
        let [why, explanation, fix, details] = if perfect {
            Default::default()
        } else {
            signal_reason(locale, code, raw, o.capability_reason.trim())
        };
        let why = why.as_str();
        let reason = if perfect || why.is_empty() {
            String::new()
        } else if is_en {
            format!("Not achieved: {why}")
        } else {
            format!("未达成：{why}")
        };
        let passthrough = twilight_core::tae::dsp::dsd_passthrough(info);
        let engaged = processing.dsp_enabled && info.dsp_active && !passthrough && !o.output_released;
        let mut chips = vec![];
        let mut add = |label: &str, tone: Tone, hint: &str| {
            chips.push(HifiStatusChip {
                label: label.into(),
                tone,
                tooltip: Some(hint.into()),
            })
        };
        if o.output_released {
            add(
                if is_en {
                    "Device Released"
                } else {
                    "设备已释放"
                },
                Tone::Muted,
                if is_en {
                    "Audio device will be reacquired when playback resumes"
                } else {
                    "继续播放时重新获取音频设备"
                },
            )
        } else {
            add(
                "Source Exact",
                if o.source_exact {
                    Tone::Success
                } else {
                    Tone::Muted
                },
                if o.source_exact {
                    if is_en {
                        "Source format unmodified (Source Exact)"
                    } else {
                        "源格式未改写（Source Exact）"
                    }
                } else {
                    first(&[
                        why,
                        if is_en {
                            "Source path is not Exact (lossy/format converted)"
                        } else {
                            "源路径非 Exact（有损/格式变更等）"
                        },
                    ])
                },
            );
            add(
                "Output Perfect",
                if o.output_perfect {
                    Tone::Success
                } else if o.supports_output_perfect {
                    Tone::Warning
                } else {
                    Tone::Muted
                },
                if o.output_perfect {
                    if is_en {
                        "Output chain verified passthrough (Output Perfect)"
                    } else {
                        "输出链已验证直通（Output Perfect）"
                    }
                } else {
                    first(&[
                        why,
                        if is_en {
                            "Output chain not yet verified as bit-perfect passthrough"
                        } else {
                            "当前输出链尚未验证为 bit-perfect 直通"
                        },
                    ])
                },
            );
            if sdm {
                add(
                    &format!("SDM · DSD{} · {transport}", o.actual_dsd_rate),
                    Tone::Success,
                    if is_en { "PCM modulated to 1-bit DSD" } else { "PCM 已调制为 1-bit DSD" },
                );
            } else if sdm_fallback {
                add(
                    if is_en { "SDM · PCM fallback" } else { "SDM · 已回退 PCM" },
                    Tone::Warning,
                    &o.dsd_conversion_reason,
                );
            } else if o.resampled {
                add(
                    "Resampled",
                    Tone::Warning,
                    if is_en {
                        "Sample rate or format was resampled"
                    } else {
                        "采样率或格式发生重采样"
                    },
                )
            }
            if engaged {
                add(
                    "DSP",
                    Tone::Warning,
                    if is_en {
                        "DSP chain is modifying samples"
                    } else {
                        "DSP 处理链正在改变样本"
                    },
                )
            }
            if exclusive {
                add(
                    "Exclusive",
                    Tone::Success,
                    if is_en {
                        "Exclusive mode (configured, not runtime proof)"
                    } else {
                        "独占模式（设置态，非实时证明）"
                    },
                )
            }
            if !o.access_mode.is_empty() {
                let access = match o.access_mode.as_str() {
                    "shared" => "Shared",
                    "exclusive" => "Exclusive",
                    "hog" => "Hog",
                    "direct" => "Direct",
                    "plugin" => "Plugin",
                    s => s,
                };
                add(
                    access,
                    if o.access_mode == "shared" {
                        Tone::Muted
                    } else {
                        Tone::Success
                    },
                    if o.access_mode == "shared" {
                        if is_en {
                            "Shared mode goes through the system mixer and is usually not bit-perfect"
                        } else {
                            "Shared 模式会经系统混音，通常不是 bit-perfect"
                        }
                    } else if is_en {
                        "Current access mode"
                    } else {
                        "当前访问模式"
                    },
                )
            }
            let s = &o.native_dsd_runtime_state;
            if (!s.is_empty() && s != "unsupported")
                || o.driver_native_dsd_capable
                || o.native_dsd_requested_rate > 0
                || o.native_dsd_explicitly_capable
            {
                let label = match s.as_str() {
                    "candidate" => "Native DSD Candidate",
                    "unproven" => "Native DSD Unproven",
                    "mismatch" => "Native DSD Mismatch",
                    "proven" => "Native DSD Proven",
                    _ => "Native DSD Unsupported",
                };
                let n = [
                    o.native_dsd_actual_rate,
                    o.native_dsd_requested_rate,
                    *o.driver_native_dsd_sample_rates.first().unwrap_or(&0),
                ]
                .into_iter()
                .find(|v| *v > 0);
                add(
                    &format!(
                        "{}{}",
                        label,
                        n.map(|v| format!(" {}", rate(v))).unwrap_or_default()
                    ),
                    match s.as_str() {
                        "proven" => Tone::Success,
                        "candidate" | "unproven" | "mismatch" => Tone::Warning,
                        _ => Tone::Muted,
                    },
                    if is_en {
                        "Runtime Native DSD state (device filter != active output mode)"
                    } else {
                        "运行时 Native DSD 状态（列表筛选≠当前输出模式）"
                    },
                );
            }
        }
        self.chips = chips;
        let dsd = matches!(format.to_ascii_lowercase().as_str(), "dsf" | "dff")
            || info.codec.eq_ignore_ascii_case("dsd");
        let iso = format.eq_ignore_ascii_case("iso");
        let native_dsd =
            o.is_dsd || matches!(o.dsd_mode.as_str(), "native" | "dop" | "unsupported");
        let source = if dsd || iso {
            let kind = if iso {
                "SACD ISO".into()
            } else if matches!(format.to_ascii_lowercase().as_str(), "dsf" | "dff") {
                format.to_ascii_uppercase()
            } else {
                "DSD".into()
            };
            let n = if o.dsd_rate > 0 {
                o.dsd_rate
            } else {
                match info.source_sample_rate {
                    20_000_000.. => 512,
                    10_000_000.. => 256,
                    5_000_000.. => 128,
                    2_500_000.. => 64,
                    _ => 0,
                }
            };
            if n > 0 {
                format!("{kind} DSD{n}")
            } else {
                format!("{kind} DSD")
            }
        } else {
            let mut parts = vec![first(&[&info.codec, "Source"]).to_owned()];
            if info.source_bit_depth > 0 {
                parts.push(format!("{}bit", info.source_bit_depth))
            }
            if info.source_sample_rate > 0 {
                parts.push(rate(info.source_sample_rate))
            }
            parts.join(" ")
        };
        let decoded = pcm(
            &info.decoded_sample_format,
            info.decoded_bit_depth,
            info.decoded_channels,
        );
        let decoded = if sdm {
            format!("{decoded} -> SDM DSD{} ({transport})", o.actual_dsd_rate)
        } else if dsd || native_dsd {
            match o.dsd_mode.as_str() {
                "native" => "Native DSD path".into(),
                "dop" => format!("DoP carrier {decoded}"),
                "unsupported" if iso => "SACD unsupported".into(),
                _ => format!("PCM fallback {decoded}"),
            }
        } else {
            decoded
        };
        let route = first(&[&o.actual_backend, &info.actual_backend]);
        let out = pcm(
            first(&[&o.actual_output_format, &info.actual_output_format]),
            if o.actual_bit_depth == 0 {
                info.actual_bit_depth
            } else {
                o.actual_bit_depth
            },
            if o.actual_channels == 0 {
                info.actual_channels
            } else {
                o.actual_channels
            },
        );
        self.output_chain_summary = if o.output_released {
            if is_en {
                "Audio device released; reacquired on resume"
            } else {
                "音频设备已释放，继续播放时重新获取"
            }
            .into()
        } else {
            format!(
                "{source} -> {decoded} -> {} -> {out} -> {}",
                if route.is_empty() {
                    "Backend pending"
                } else {
                    backend(route)
                },
                if perfect {
                    "Bit Perfect".into()
                } else if why.is_empty() {
                    "Not Bit Perfect".into()
                } else {
                    format!("Not Bit Perfect ({why})")
                }
            )
        };
        let lat = &o.latency_info;
        let total = lat.total_latency_ms;
        let frames = if o.buffer_size_frames > 0 {
            o.buffer_size_frames
        } else {
            info.buffer_size_frames
        };
        self.output_latency_text = if o.output_released {
            if is_en {
                "No output latency while device is released"
            } else {
                "设备释放期间无输出延迟"
            }
            .into()
        } else {
            format!(
                "Buffer {:.1} ms · Driver {:.1} ms · Total {:.*} ms{}",
                lat.buffer_latency_ms,
                lat.output_latency_ms,
                usize::from(total < 10.),
                total,
                if frames > 0 {
                    format!(" · {frames} frames")
                } else {
                    String::new()
                }
            )
        };
        let d = &o.diagnostics;
        let rq = stage
            .map(|s| s.resampler_quality.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(requested_quality);
        let sig = &mut self.signal;
        sig.present = true;
        sig.source_exact = o.source_exact;
        sig.output_perfect = o.output_perfect;
        sig.output_capable = o.supports_output_perfect;
        sig.exclusive = exclusive;
        sig.gapless = processing.gapless;
        sig.clip_guard = processing.clip_guard;
        sig.dsp = processing.dsp_enabled;
        sig.dsd_passthrough = passthrough;
        sig.engaged = engaged;
        sig.eq_active = engaged && info.eq_active;
        sig.out_node = format!(
            "{} · {}",
            if self.output_backend.is_empty() {
                "OUTPUT".into()
            } else {
                self.output_backend.to_uppercase()
            },
            if o.output_released {
                "RELEASED"
            } else if exclusive {
                "EXCLUSIVE"
            } else {
                "SHARED"
            }
        );
        sig.preload = info.preload_ready;
        sig.gapless_reason = info.gapless_blocked_reason.clone();
        sig.gapless_status = gapless(
            locale,
            processing.gapless,
            info.gapless_active,
            info.preload_ready,
            &info.gapless_blocked_reason,
        );
        sig.reason_code = code.into();
        sig.reason = reason;
        sig.explanation = explanation;
        sig.fix = fix;
        sig.raw = details;
        sig.diagnostics = format!(
            "Underrun {} · Drop {} · Restart {} · Lost {} · Recovery {}{} · {}",
            d.session_underrun_count,
            d.session_buffer_drop_count,
            d.driver_restart_count,
            d.device_lost_count,
            d.session_recovery_count,
            if d.driver_xrun_count > 0 {
                format!(" · Xrun {}", d.driver_xrun_count)
            } else {
                String::new()
            },
            resampler_for(locale, rq, stage)
        );
        sig.dsd = if sdm_fallback {
            match (is_en, o.dsd_conversion_reason.as_str()) {
                (true, "playback_rate_not_unity") => "SDM paused at this playback speed.".into(),
                (false, "playback_rate_not_unity") => "变速播放期间使用 PCM，恢复原速后重新启用 SDM。".into(),
                (true, "pcm_to_dsd_transport_unavailable") => "The current output does not support Native DSD or DoP at this rate.".into(),
                (false, "pcm_to_dsd_transport_unavailable") => "当前输出无法以所选倍率使用 Native DSD 或 DoP。".into(),
                (_, detail) => format!("PCM → DSD: {detail}"),
            }
        } else if o.native_dsd_runtime_reason.trim().is_empty() {
            String::new()
        } else {
            format!("Native DSD: {}", o.native_dsd_runtime_reason.trim())
        };
        sig.device_channels = o.actual_channels;
        self.output.observe(locale, o.actual_sample_rate, stage);
    }
}
