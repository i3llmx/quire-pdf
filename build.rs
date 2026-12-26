fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-changed=assets/document.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut r = winresource::WindowsResource::new();
        // 1 is the app itself; the installer points PDF files at 2.
        r.set_icon("assets/icon.ico").set_icon_with_id("assets/document.ico", "2").set("ProductName", "Quire PDF").set("FileDescription", "Quire PDF").set("LegalCopyright", "MIT licence");
        r.compile().expect("embedding the icon");
    }
}
