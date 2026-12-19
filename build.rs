fn main() {
    #[cfg(target_os = "windows")]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico");
        res.set("ProductName", "Rustydex — Rusty Photos");
        res.set("FileDescription", "Ultra fast Rust photo & video viewer");
        let _ = res.compile();
    }
}
