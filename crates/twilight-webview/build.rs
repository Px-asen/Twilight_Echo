fn main() {
    println!("cargo:rerun-if-changed=src/helper.c");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("linux") {
        return;
    }
    let mut build = cc::Build::new();
    // Compile first: a linker may drop libraries named before the objects that need them.
    let webkit = pkg_config::Config::new()
        .atleast_version("2.40")
        .cargo_metadata(false)
        .probe("webkit2gtk-4.1")
        .unwrap_or_else(|e| panic!("WebKitGTK 4.1 development package (libwebkit2gtk-4.1-dev) required: {e}"));
    build.includes(webkit.include_paths).file("src/helper.c").flag_if_supported("-Wno-deprecated-declarations");
    build.compile("twilight_webview_helper");
    pkg_config::Config::new().probe("webkit2gtk-4.1").unwrap();
}
