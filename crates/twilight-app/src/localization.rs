//! Native host locale and projection of the fixed source's localized setting copy.
use twilight_core::{AppCore, LanguagePreference};
use twilight_ui::workspaces::SettingsPageModel;

pub fn initialize_host_locale(core: &AppCore) {
    let hint = twilight_win32::locale::preferred_languages()
        .into_iter()
        .find(|language| twilight_core::i18n::match_system_locale(language).is_some());
    core.set_system_locale_hint(hint);
}

pub fn project(core: &AppCore, model: &mut SettingsPageModel) {
    model.language = core.settings().snapshot().language.tag().into();
    model.language_ui.locale = core.resolved_locale().tag().into();
    model.language_ui.title = core.t("settings.language.title");
    model.language_ui.description = core.t("settings.language.description");
    model.language_ui.system_label = core.t("settings.language.system");
    model.language_ui.chinese_label = core.t("settings.language.zh-CN");
    model.language_ui.english_label = core.t("settings.language.en-US");
}

pub fn save_preference(
    core: &AppCore,
    value: &str,
) -> twilight_core::CoreResult<twilight_core::AppSettings> {
    let preference = LanguagePreference::parse_lossy(value);
    core.update_settings(|settings| settings.language = preference)
}
