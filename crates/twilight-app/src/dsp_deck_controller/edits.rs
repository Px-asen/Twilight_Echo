use serde_json::{Value, json};
use twilight_core::tae::{DspNode, DspNodeType as K, ReplayGainMode as Mode, dsp::RackState};
use twilight_shell::hifi_dsp::{Action as A, Deck};
fn node(r: &mut RackState, k: K) -> &mut DspNode {
    if let Some(i) = r.graph.nodes.iter().position(|n| n.node_type == k) {
        return &mut r.graph.nodes[i];
    }
    let p = &r.processing;
    let (id, enabled, params) = match k {
        K::Equalizer => (
            "equalizer",
            p.eq_enabled,
            json!({"mode":p.eq_mode,"preampDb":p.eq_preamp,"bands":p.eq_bands}),
        ),
        K::Crossfeed => (
            "crossfeed",
            p.crossfeed_enabled,
            json!({"algorithm":p.crossfeed_algorithm,"strength":p.crossfeed_strength,"delayMs":p.crossfeed_delay_ms,"cutoffHz":p.crossfeed_cutoff_hz}),
        ),
        K::Convolver => (
            "convolver",
            p.convolver_enabled,
            json!({"impulseResponsePath":p.convolver_ir_path,"wet":p.convolver_wet,"dry":p.convolver_dry,"gainDb":p.convolver_gain_db,"delayMs":p.convolver_delay_ms,"polarityInverted":p.convolver_polarity_inverted}),
        ),
        K::ReplayGain => (
            "replay-gain",
            p.volume_normalization != Mode::Off,
            json!({"mode":p.volume_normalization,"preampDb":p.replay_gain_preamp,"fallbackDb":p.replay_gain_fallback,"clip":p.replay_gain_clip,"targetLufs":p.loudnorm_target_lufs,"truePeakCeilingDb":p.loudnorm_true_peak_ceiling_db}),
        ),
        K::StereoField => ("stereo-field", false, json!({"width":1.0})),
        K::ChannelStrip => ("channel-strip", false, json!({"channels":[]})),
        _ => unreachable!(),
    };
    let mut id = id.to_owned();
    while r.graph.nodes.iter().any(|n| n.id == id) {
        id.push_str("-deck")
    }
    let i = r
        .graph
        .nodes
        .iter()
        .position(|n| {
            n.node_type == K::NativePlugin && n.extra.get("pluginAbiVersion") == Some(&json!(1))
        })
        .unwrap_or(r.graph.nodes.len());
    r.graph.nodes.insert(
        i,
        DspNode {
            id,
            node_type: k,
            enabled,
            bypassed: false,
            label: None,
            params: params.as_object().unwrap().clone(),
            extra: Default::default(),
        },
    );
    &mut r.graph.nodes[i]
}
fn master(r: &mut RackState, active: bool) {
    r.processing.dsp_enabled = active;
    r.processing.direct_mode = !active;
    r.graph.enabled = active;
    r.graph.bypass_all = !active;
}
fn switch(n: &mut DspNode, active: bool) {
    n.enabled = active;
    if active {
        n.bypassed = false
    }
}
pub(super) fn edit(r: &mut RackState, a: &A) -> Result<(), String> {
    let d = Deck::project(r);
    let p = &mut r.processing;
    match a {
        A::Master(x) => master(r, *x),
        A::Clip(x) => p.clip_guard = *x,
        A::Equalizer(x) => {
            p.eq_enabled = *x;
            switch(node(r, K::Equalizer), *x)
        }
        A::Crossfeed(x) => {
            p.crossfeed_enabled = *x;
            switch(node(r, K::Crossfeed), *x)
        }
        A::Strength(x) => {
            p.crossfeed_strength = bounded(*x, 0., 1.)?;
            node(r, K::Crossfeed)
                .params
                .insert("strength".into(), json!(x));
        }
        A::Convolver(x) => {
            master(r, true);
            r.processing.convolver_enabled = *x;
            switch(node(r, K::Convolver), *x);
        }
        A::SetIr(path) => {
            let enabled = !path.is_empty();
            r.processing.convolver_enabled = enabled;
            r.processing.convolver_ir_path = path.clone();
            let n = node(r, K::Convolver);
            switch(n, enabled);
            n.params.remove("impulseResponseAssetId");
            n.params.insert("impulseResponsePath".into(), json!(path));
        }
        A::Mode(m) => {
            p.volume_normalization = *m;
            let n = node(r, K::ReplayGain);
            switch(n, *m != Mode::Off);
            n.params.insert("mode".into(), json!(m));
        }
        A::Preamp(x) => {
            let x = bounded(*x, -12., 12.)?;
            master(r, true);
            r.processing.replay_gain_preamp = x;
            node(r, K::ReplayGain)
                .params
                .insert("preampDb".into(), json!(x));
        }
        A::Balance(x) | A::Width(x) => {
            let balance = matches!(a, A::Balance(_));
            let val = if balance {
                bounded(*x, -1., 1.)?
            } else {
                bounded(*x, 0., 2.)?
            };
            let n = node(r, K::StereoField);
            n.params
                .insert(if balance { "balance" } else { "width" }.into(), json!(val));
            if (balance && val != 0.) || (!balance && val != 1.) {
                switch(n, true)
            }
        }
        A::InvertLeft(x) | A::InvertRight(x) => {
            let i = usize::from(matches!(a, A::InvertRight(_)));
            phase(r, i, *x)?;
        }
        A::Reset => {
            if d.stereo_active() {
                if let Some(n) = r
                    .graph
                    .nodes
                    .iter_mut()
                    .find(|n| n.node_type == K::StereoField)
                {
                    for (k, v) in [
                        ("width", json!(1.)),
                        ("balance", json!(0.)),
                        ("midGainDb", json!(0.)),
                        ("sideGainDb", json!(0.)),
                        ("swap", json!(false)),
                        ("mono", json!(false)),
                        ("invertLeft", json!(false)),
                        ("invertRight", json!(false)),
                    ] {
                        if n.params.contains_key(k) {
                            n.params.insert(k.into(), v);
                        }
                    }
                }
                if d.left {
                    phase(r, 0, false)?
                }
                if d.right {
                    phase(r, 1, false)?
                }
            }
        }
        A::ChooseIr => return Err("请先选择 IR 文件".into()),
    }
    Ok(())
}
fn bounded(x: f64, min: f64, max: f64) -> Result<f64, String> {
    if x.is_finite() && (min..=max).contains(&x) {
        Ok(x)
    } else {
        Err("DSP 参数超出范围".into())
    }
}
fn phase(r: &mut RackState, i: usize, inverted: bool) -> Result<(), String> {
    // The engine multiplies signs in BOTH processors. Store polarity in one stage only or it cancels.
    if let Some(n) = r
        .graph
        .nodes
        .iter_mut()
        .find(|n| n.node_type == K::StereoField)
    {
        let k = if i == 0 { "invertLeft" } else { "invertRight" };
        if n.params.contains_key(k) {
            n.params.insert(k.into(), false.into());
        }
    }
    if !inverted && !r.graph.nodes.iter().any(|n| n.node_type == K::ChannelStrip) {
        return Ok(());
    }
    let n = node(r, K::ChannelStrip);
    let a = n
        .params
        .entry("channels")
        .or_insert_with(|| json!([]))
        .as_array_mut()
        .ok_or("声道条的 channels 格式无效")?;
    while a.len() <= i {
        a.push(json!({}));
    }
    let channel = a[i].as_object_mut().ok_or("声道条包含无法识别的声道参数")?;
    channel.remove("polarity");
    channel.insert("polarityInverted".into(), Value::Bool(inverted));
    if inverted {
        switch(n, true)
    }
    Ok(())
}
