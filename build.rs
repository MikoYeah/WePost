fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/icons/icon.ico");
    // Embed Windows DPI-awareness and compatibility manifest when targeting MSVC/GNU Windows.
    #[cfg(target_os = "windows")]
    {
        let manifest = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0" xmlns:asmv3="urn:schemas-microsoft-com:asm.v3">
  <assemblyIdentity version="3.0.8.0" processorArchitecture="*" name="MikoYeah.WePost" type="win32"/>
  <description>WePost — Pure Rust + GPUI Native API Client</description>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
  <asmv3:application>
    <asmv3:windowsSettings>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
      <longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware>
    </asmv3:windowsSettings>
  </asmv3:application>
</assembly>"#;
        let out_dir = std::env::var("OUT_DIR").unwrap_or_default();
        let manifest_path = std::path::Path::new(&out_dir).join("wepost.exe.manifest");
        if std::fs::write(&manifest_path, manifest).is_ok() {
            let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
            if target_env == "msvc" {
                println!("cargo:rustc-link-arg-bin=WePost=/MANIFEST:EMBED");
                println!(
                    "cargo:rustc-link-arg-bin=WePost=/MANIFESTINPUT:{}",
                    manifest_path.display()
                );
            }
        }
    }
}
