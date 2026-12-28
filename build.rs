fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/icons/icon.ico");
    // Note: `gpui_platform_windows` (v0.3+) already embeds a Windows RT_MANIFEST
    // resource (PerMonitorV2 DPI awareness + visual styles). Passing an extra
    // `/MANIFEST:EMBED` here triggers MSVC CVTRES CVT1100 (duplicate MANIFEST:1).
}
