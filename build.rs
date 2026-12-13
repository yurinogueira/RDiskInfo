fn main() {
    println!("cargo:rerun-if-changed=dist/rdiskinfo.ico");
    #[cfg(target_os = "windows")]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("dist/rdiskinfo.ico");
        res.set("ProductName", "RDiskInfo");
        res.set(
            "FileDescription",
            "RDiskInfo - S.M.A.R.T. & Disk Diagnostics Viewer",
        );
        if let Err(err) = res.compile() {
            panic!("Failed to compile Windows resources: {err}");
        }
    }
}
