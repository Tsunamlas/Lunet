//! Gives the program its icon, its manifest and what Explorer says about it.
fn main() {
    println!("cargo:rerun-if-changed=res");
    // A Windows N installation can lack Media Foundation. Only loading a recording
    // uses its entry points, so the rest of the shell must still be able to start.
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bins=/DEFAULTLIB:delayimp.lib");
        println!("cargo:rustc-link-arg-bins=/DELAYLOAD:mfplat.dll");
        println!("cargo:rustc-link-arg-bins=/DELAYLOAD:mfreadwrite.dll");
    }
    let mut r = winresource::WindowsResource::new();
    r.set_icon("res/lunet.ico")
        .set_manifest_file("res/lunet.manifest")
        .set("ProductName", "Lunet")
        .set("FileDescription", "Lunet")
        .set("CompanyName", "Lunet contributors")
        .set("OriginalFilename", "Lunet.exe")
        .set("InternalName", "Lunet")
        .set("LegalCopyright", "Lunet contributors, GPL-3.0");
    if let Err(e) = r.compile() {
        // The program works without it, for those who build without the resource compiler.
        println!("cargo:warning=no icon: {e}");
    }
}
