//! The original one-directory invocation still runs the Studio fixture. The
//! main-window motion suites can share this linked binary and run in separate
//! processes, each with its own GPUI application, isolated profile and output.
use std::{ffi::OsStr, path::PathBuf};
use twilight_app::app_controller as app;

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args_os().skip(1);
    let first = args.next().ok_or_else(|| {
        anyhow::anyhow!("expected fresh evidence directory, or --probe CASE DIRECTORY")
    })?;
    if first != OsStr::new("--probe") {
        return app::appearance_studio_probe::run(first.into());
    }
    let case = args
        .next()
        .and_then(|s| s.into_string().ok())
        .ok_or_else(|| anyhow::anyhow!("expected probe name"))?;
    let out: PathBuf = args
        .next()
        .ok_or_else(|| anyhow::anyhow!("expected evidence directory"))?
        .into();
    anyhow::ensure!(args.next().is_none(), "unexpected trailing argument");
    match case.as_str() {
        "html-experience" => {unsafe{std::env::set_var("TWILIGHT_GPUI_HTML_EXPERIENCE","1");} app::appearance_studio_probe::run(out.join("window"))},
        "about-motion" => {unsafe{std::env::set_var("TWILIGHT_GPUI_ABOUT_MOTION","1");} app::appearance_studio_probe::run(out.join("window"))},
        "opra-motion" => {unsafe{std::env::set_var("TWILIGHT_GPUI_OPRA_MOTION","1");} app::appearance_studio_probe::run(out.join("window"))},
        "app-update-ui" => {unsafe{std::env::set_var("TWILIGHT_GPUI_APP_UPDATE_UI","1");} app::appearance_studio_probe::run(out.join("window"))},
        "zones-page" => {unsafe{std::env::set_var("TWILIGHT_GPUI_ZONES_PAGE","1");} app::appearance_studio_probe::run(out.join("window"))},
        "dsp-knob" => {unsafe{std::env::set_var("TWILIGHT_GPUI_DSP_KNOB","1");} app::appearance_studio_probe::run(out.join("window"))},
        "library-health" => {unsafe{std::env::set_var("TWILIGHT_GPUI_LIBRARY_HEALTH","1");} app::appearance_studio_probe::run(out.join("window"))},
        "remote-management" => {unsafe{std::env::set_var("TWILIGHT_GPUI_REMOTE_MANAGEMENT","1");} app::appearance_studio_probe::run(out.join("window"))},
        "music-focus" => {unsafe{std::env::set_var("TWILIGHT_GPUI_MUSIC_FOCUS","1");} app::appearance_studio_probe::run(out.join("window"))},
        "offline-migration" => app::appearance_studio_probe::run(out.join("window")),
        "advanced-css" => {unsafe{std::env::set_var("TWILIGHT_GPUI_ADVANCED_CSS","1");} app::appearance_studio_probe::run(out.join("window"))},
        "css-visibility" => {unsafe{std::env::set_var("TWILIGHT_GPUI_ADVANCED_CSS","1");std::env::set_var("TWILIGHT_GPUI_CSS_VISIBILITY","1");} app::appearance_studio_probe::run(out.join("window"))},
        "css-font-stack" => {unsafe{std::env::set_var("TWILIGHT_GPUI_ADVANCED_CSS","1");std::env::set_var("TWILIGHT_GPUI_CSS_FONT_STACK","1");} app::appearance_studio_probe::run(out.join("window"))},
        "css-text-flow" => {unsafe{std::env::set_var("TWILIGHT_GPUI_ADVANCED_CSS","1");std::env::set_var("TWILIGHT_GPUI_CSS_TEXT_FLOW","1");} app::appearance_studio_probe::run(out.join("window"))},
        "network-page" => {unsafe{std::env::set_var("TWILIGHT_GPUI_NETWORK_FORM","1");std::env::set_var("TWILIGHT_GPUI_NETWORK_PAGE","1");} app::appearance_studio_probe::run(out.join("window"))},
        "network-form" => {unsafe{std::env::set_var("TWILIGHT_GPUI_NETWORK_FORM","1");} app::appearance_studio_probe::run(out.join("window"))},
        "mini-equalizer" => app::navigation_motion_probe::run_mini_eq(out),
        "account-motion" => app::navigation_motion_probe::run_accounts(out),
        "wizard-scenes" | "wizard-primary" | "onboarding" => {
            if case=="wizard-primary"{unsafe{std::env::set_var("TWILIGHT_GPUI_WIZARD_PRIMARY","1");}}
            if case=="wizard-scenes"{unsafe{std::env::set_var("TWILIGHT_GPUI_WIZARD_SCENES","1");}}
            app::navigation_motion_probe::run_welcome(out)
        },
        "queue-workspace" => app::queue_entries_probe::run_workspace(out),
        "settings-switch" => app::settings_hotkeys_probe::run_switch(out),
        "standard-seek" => {unsafe{std::env::set_var("TWILIGHT_GPUI_SEEK_DETAILS","1");std::env::set_var("TWILIGHT_GPUI_STANDARD_PLAYER","1");} app::appearance_studio_probe::run(out.join("window"))},
        "settings-hotkeys" => app::settings_hotkeys_probe::run(out),
        "window-restore" => app::saved_main_window::probe::run(out),
        "collection-covers"|"collection-covers-dark" => app::collection_grids_probe::run_covers(out,case=="collection-covers-dark"),
        "workshop-css-editor" => {
            unsafe{std::env::set_var("TWILIGHT_GPUI_STUDIO_TRIAL","1");std::env::set_var("TWILIGHT_GPUI_WORKSHOP_CSS_EDITOR","1");}
            std::fs::create_dir_all(&out)?;app::appearance_studio_probe::run(out.join("evidence"))
        }
        "collection-history" => app::collection_grids_probe::run_history(out),
        "recent-input" => app::recent_main_probe::run_input(out),
        "recent-selection" => app::recent_main_probe::run_selection(out),
        "queue-entries" => app::queue_entries_probe::run(out),
        "search-detail" => app::search_controls_probe::run_detail(out),
        "recent-credits" => {unsafe{std::env::set_var("TWILIGHT_GPUI_RECENT_CREDIT_PROBE","1");} app::search_controls_probe::run_detail(out)},
        "search-controls" | "command-palette-controls" => app::search_controls_probe::run(out,case=="command-palette-controls"),
        "workspace" => app::navigation_motion_probe::run_workspaces(out),
        "playlist-name" => {
            // No UI thread exists until the selected fixture starts.
            unsafe {
                std::env::set_var("TWILIGHT_GPUI_NAME_ENTRY_ONLY", "1");
            }
            app::navigation_motion_probe::run_workspaces(out)
        }
        "routes" => app::navigation_motion_probe::run_routes(out),
        "reorder" => app::navigation_motion_probe::run_reorder(out),
        "navigation" => app::navigation_motion_probe::run(out),
        "drawers" => app::drawer_motion_probe::run(out),
        "navigation-data" | "navigation-data-restore" | "navigation-data-editor" => app::navigation_data_probe::run(out, case=="navigation-data-restore", case=="navigation-data-editor"),
        "powerpulse" => app::powerpulse_panel::run_probe(out),
        "echo-compat" => app::echo_panel_probe::run(out),
        "plugin-contribution-page" => app::plugin_route_probe::run(out),
        "sdk-battery" | "sdk-battery-modified" => app::sdk_collection_probe::battery::run(out,case=="sdk-battery-modified"),
        "sdk-collection" | "sdk-collection-error" | "sdk-collection-controls" | "sdk-collection-modified" | "sdk-collection-restricted" => app::sdk_collection_probe::run(out,&case),
        "host-panels" => app::host_panel_motion_probe::run(out),
        "playing" => app::playback_surface_probe::run(out),
        "notices" | "dialogs" | "history-disclosure" | "catalog-keyboard" | "catalog-actions" | "collection-actions" | "catalog-locator" | "import-choices" => {
            let flag = match case.as_str() {
                "notices" => "TWILIGHT_GPUI_NOTICE_MOTION",
                "dialogs" => "TWILIGHT_GPUI_DIALOG_MOTION",
                "import-choices" => "TWILIGHT_GPUI_IMPORT_CHOICES",
                "catalog-locator" => "TWILIGHT_GPUI_CATALOG_LOCATOR",
                "collection-actions" => "TWILIGHT_GPUI_COLLECTION_ACTIONS",
                "catalog-actions" => "TWILIGHT_GPUI_CATALOG_ACTIONS",
                "catalog-keyboard" => "TWILIGHT_GPUI_CATALOG_KEYBOARD",
                _ => "TWILIGHT_GPUI_HISTORY_DISCLOSURE",
            };
            unsafe {
                std::env::set_var(flag, "1");
            }
            std::thread::Builder::new()
                .name("motion-fixture-ui".into())
                .stack_size(16 * 1024 * 1024)
                .spawn(move || app::manual_members_probe::run(out))?
                .join()
                .map_err(|_| anyhow::anyhow!("motion fixture panicked"))?
        }
        _ => anyhow::bail!("unknown probe: {case}"),
    }
}
