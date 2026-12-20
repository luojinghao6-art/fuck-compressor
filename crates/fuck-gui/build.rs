fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../../assets/icon/fuck.ico");
    // Check the TARGET os (not #[cfg], which would test the host that compiles build.rs):
    // winresource itself builds everywhere, so cross-compiling for Windows also gets resources.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../../assets/icon/fuck.ico");
        res.set("FileDescription", "Fuck Compress - self-developed compression engine (GUI)");
        res.set("ProductName", "Fuck Compress");
        res.set("FileVersion", "0.4.0");
        res.set("ProductVersion", "0.4.0");
        res.set("OriginalFilename", "fuck-gui.exe");
        res.set("LegalCopyright", "PolyForm Noncommercial 1.0.0");
        res.compile().expect("failed to compile Windows resources (windres)");
    }
}
