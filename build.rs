fn main() {
    // Embed the application icon in the Windows executable.
    #[cfg(windows)]
    {
        if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
            let mut resource = winresource::WindowsResource::new();
            resource.set_icon("assets/libdock.ico");
            resource
                .compile()
                .expect("failed to embed the Windows icon");
        }
    }
    println!("cargo:rerun-if-changed=assets/libdock.ico");
    println!("cargo:rerun-if-changed=build.rs");
}
