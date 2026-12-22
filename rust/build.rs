//! Icon, version and manifest inside the program file.

use std::path::Path;
use std::process::Command;

const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <dependency><dependentAssembly>
    <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0" processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
  </dependentAssembly></dependency>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1"><application>
    <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
  </application></compatibility>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3"><security><requestedPrivileges>
    <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
  </requestedPrivileges></security></trustInfo>
  <application xmlns="urn:schemas-microsoft-com:asm.v3"><windowsSettings>
    <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true</dpiAware>
    <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
    <longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware>
  </windowsSettings></application>
</assembly>
"#;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../assets/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out = std::env::var("OUT_DIR").expect("set by cargo");
    let out = Path::new(&out);
    let version = std::env::var("CARGO_PKG_VERSION").expect("set by cargo");
    let numbers = version.split('.').chain(["0"]).collect::<Vec<_>>().join(",");
    let icon = Path::new(&std::env::var("CARGO_MANIFEST_DIR").expect("set by cargo")).join("../assets/icon.ico").display().to_string().replace('\\', "/");
    let script = format!(
        r#"#pragma code_page(65001)
1 ICON "{icon}"
1 24 "app.manifest"
1 VERSIONINFO FILEVERSION {numbers} PRODUCTVERSION {numbers} FILEOS 0x40004 FILETYPE 1
{{ BLOCK "StringFileInfo" {{ BLOCK "040904b0" {{
  VALUE "CompanyName", "Peter11300"
  VALUE "FileDescription", "LyricsMarquee"
  VALUE "FileVersion", "{version}"
  VALUE "LegalCopyright", "MIT License"
  VALUE "OriginalFilename", "LyricsMarquee.exe"
  VALUE "ProductName", "LyricsMarquee"
  VALUE "ProductVersion", "{version}"
}} }} BLOCK "VarFileInfo" {{ VALUE "Translation", 0x409, 1200 }} }}
"#
    );
    std::fs::write(out.join("app.manifest"), MANIFEST).expect("write the manifest");
    std::fs::write(out.join("app.rc"), script).expect("write the resource script");
    let done = Command::new("windres").current_dir(out).args(["app.rc", "-O", "coff", "-o", "app.o"]).status();
    assert!(done.is_ok_and(|s| s.success()), "windres (part of MinGW) is needed to build the program");
    // The tests as well: without the manifest Windows gives them an old library that lacks some functions
    println!("cargo:rustc-link-arg={}", out.join("app.o").display());
}
