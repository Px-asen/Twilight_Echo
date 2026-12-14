//! Native host locale and projection of the fixed source's localized setting copy.
use twilight_core::{AppCore, AppLocale, LanguagePreference};
use twilight_ui::{ActiveLocaleState, UiLocale, workspaces::SettingsPageModel};
use twilight_win32::locale::{Win32Locale, set_active_locale};

/// Publish the resolved language, never the raw preference (which can be `system`).
pub(crate) fn apply_locale(locale: AppLocale, cx: &mut gpui::App) {
    let (ui, native) = match locale {
        AppLocale::ZhCn => (UiLocale::ZhCn, Win32Locale::ZhCn),
        AppLocale::EnUs => (UiLocale::EnUs, Win32Locale::EnUs),
    };
    set_active_locale(native);
    ActiveLocaleState::set_global(cx, ui);
    cx.refresh_windows();
}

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

fn save_error_prefix(locale: AppLocale) -> &'static str {
    twilight_core::pick(locale, "保存设置失败：", "Could not save settings: ")
}

pub(crate) fn settings_save_error(locale: AppLocale, error: impl std::fmt::Display) -> String {
    format!("{}{error}", save_error_prefix(locale))
}

pub(crate) fn is_settings_save_error(error: &str) -> bool {
    AppLocale::ALL.into_iter().any(|locale| error.starts_with(save_error_prefix(locale)))
}

pub fn save_preference(
    core: &AppCore,
    value: &str,
) -> twilight_core::CoreResult<twilight_core::AppSettings> {
    let preference = LanguagePreference::parse_lossy(value);
    core.update_settings(|settings| settings.language = preference)
}
