//! On Windows, puts the icon and the product details inside the .exe, so Explorer, the taskbar
//! and the Start menu show Woodshed's icon.
fn main() {
    println!("cargo:rerun-if-changed=assets/icon/icon.ico");
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon/icon.ico")
            .set("ProductName", "Woodshed")
            .set("FileDescription", "Woodshed")
            .set("LegalCopyright", "Copyright (c) 2026 The Woodshed authors. PolyForm Noncommercial 1.0.0.");
        if let Err(e) = res.compile() {
            println!("cargo:warning=no icon in the .exe: {e}");
        }
    }
}
