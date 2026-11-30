//! On Windows, put the app icon and version info into `review.exe` (T-177),
//! so Explorer, the taskbar and the Start menu show it.

fn main() {
    println!("cargo:rerun-if-changed=assets/AppIcon.ico");
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/AppIcon.ico")
            .set("ProductName", "Review")
            .set(
                "FileDescription",
                "Review: keyboard-driven pull request review",
            );
        if let Err(e) = res.compile() {
            // A missing resource compiler costs the icon, not the build.
            println!("cargo:warning=no icon in review.exe: {e}");
        }
    }
}
