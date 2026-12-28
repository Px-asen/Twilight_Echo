//! Native faces generated from the same packaged outlines as the Electron UI.

pub fn register_bundled_fonts(cx: &gpui::App) -> anyhow::Result<()> {
    use std::borrow::Cow;
    let fonts: &[&'static [u8]] = &[
        include_bytes!("../../../resources/font/native/primeicons.ttf"),
        include_bytes!("../../../resources/font/native/Phosphor.ttf"),
        include_bytes!("../../../resources/font/native/Phosphor-Bold.ttf"),
        include_bytes!("../../../resources/font/native/Phosphor-Fill.ttf"),
        include_bytes!("../../../resources/font/native/DeckMono-400.ttf"),
        include_bytes!("../../../resources/font/native/DeckMono-600.ttf"),
        include_bytes!("../../../resources/font/native/DeckMono-700.ttf"),
        include_bytes!("../../../resources/font/native/Inter-400.ttf"),
        include_bytes!("../../../resources/font/native/ArchiveSerif-500.ttf"),
        include_bytes!("../../../resources/font/native/Inter-500.ttf"),
        include_bytes!("../../../resources/font/native/Inter-600.ttf"),
        include_bytes!("../../../resources/font/native/Inter-650.ttf"),
        include_bytes!("../../../resources/font/native/Inter-700.ttf"),
        include_bytes!("../../../resources/font/native/Inter-800.ttf"),
        include_bytes!("../../../resources/font/native/Inter-850.ttf"),
        include_bytes!("../../../resources/font/native/Inter-900.ttf"),
        include_bytes!("../../../resources/font/native/SpaceGrotesk-400.ttf"),
        include_bytes!("../../../resources/font/native/SpaceGrotesk-500.ttf"),
        include_bytes!("../../../resources/font/native/SpaceGrotesk-600.ttf"),
        include_bytes!("../../../resources/font/native/SpaceGrotesk-650.ttf"),
        include_bytes!("../../../resources/font/native/SpaceGrotesk-700.ttf"),
        include_bytes!("../../../resources/font/native/MiSans-Regular.ttf"),
        include_bytes!("../../../resources/font/native/MiSans-Medium.ttf"),
        include_bytes!("../../../resources/font/native/MiSans-Bold.ttf"),
        include_bytes!("../../../resources/font/native/MiSans-Heavy.ttf"),
        include_bytes!("../../../resources/font/native/Rhine-Demibold.ttf"),
        include_bytes!("../../../resources/font/native/Rhine-Light.ttf"),
        include_bytes!("../../../resources/font/native/Rhine-Regular.ttf"),
        include_bytes!("../../../resources/font/native/Rhine-Bold.ttf"),
    ];
    cx.text_system()
        .add_fonts(fonts.iter().map(|font| Cow::Borrowed(*font)).collect())
}
