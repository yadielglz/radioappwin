fn main() {
    #[cfg(target_os = "windows")]
    {
        let icon_path = "../../packaging/windows/RadioAppIcon.ico";
        println!("cargo:rerun-if-changed={icon_path}");

        let mut res = winresource::WindowsResource::new();
        res.set_icon(icon_path)
            .set("ProductName", "RadioApp Studio")
            .set("FileDescription", "RadioApp Studio Broadcast Console")
            .set("CompanyName", "Glz Technical Services | Glz Tech")
            .set("OriginalFilename", "RadioApp.exe")
            .set("InternalName", "RadioApp")
            .set(
                "LegalCopyright",
                "Copyright (c) 2026 Glz Technical Services | Glz Tech",
            );

        if let Err(err) = res.compile() {
            panic!("Failed to compile Windows PE version & icon resources: {err}");
        }
    }
}
