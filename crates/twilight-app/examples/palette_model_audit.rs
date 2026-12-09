fn main() -> Result<(), Box<dyn std::error::Error>> {
    use twilight_pages::command_palette::{Model, actions, navigation_actions, rebuild};
    let contexts = [
        twilight_core::CommandPaletteContext::default(),
        twilight_core::CommandPaletteContext {
            has_current_track: true,
            current_track_title: Some("Test song".into()),
            playing: true,
            loading: false,
            lyrics_visible: true,
            queue_len: 1207,
            can_undo_queue: true,
            undo_label: Some("移除歌曲".into()),
            translator: None,
        },
    ];
    let mut results = Vec::new();
    for context in &contexts {
        let queries = [
            "",
            ">",
            "会话",
            "> 撤销",
            "设备",
            "DSP",
            "language",
            "关闭主窗口",
        ];
        let mut filtered = Vec::new();
        for query in queries {
            let mut model = Model::default();
            rebuild(&mut model, context, query);
            filtered.push(serde_json::json!({"query":query,"rows":model.rows}));
        }
        results.push(serde_json::json!({"actions":actions(context),"filtered":filtered}));
    }
    let navigation = navigation_actions(&twilight_core::builtin_navigation_pages());
    for result in &mut results {
        result["navigation"] = serde_json::to_value(&navigation)?;
    }
    println!("{}", serde_json::to_string_pretty(&results)?);
    Ok(())
}
