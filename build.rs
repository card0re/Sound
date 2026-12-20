fn main() {
    slint_build::compile("ui/app.slint").unwrap();
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico");
        res.set("FileDescription", "Sound");
        res.set("ProductName", "Sound");
        res.set("CompanyName", "card0re");
        res.set("LegalCopyright", "Copyright (c) 2026 card0re. MIT license.");
        res.compile().unwrap();
    }
}
