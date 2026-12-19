fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../../assets/icon/fuck.ico");
    #[cfg(target_os = "windows")]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../../assets/icon/fuck.ico");
        res.set("FileDescription", "Fuck Compress - self-developed compression engine (GUI)");
        res.set("ProductName", "Fuck Compress");
        res.set("FileVersion", "0.4.0");
        res.set("ProductVersion", "0.4.0");
        res.set("OriginalFilename", "fuck-gui.exe");
        res.set("LegalCopyright", "MIT License");
        res.compile().expect("failed to compile Windows resources (windres)");
    }
}
