fn main() -> std::io::Result<()> {
    println!("cargo:rerun-if-changed=src/assets/rokku.ico");
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && std::env::var_os("CARGO_FEATURE_DESKTOP").is_some()
    {
        winresource::WindowsResource::new()
            .set_icon("src/assets/rokku.ico")
            .compile()?;
    }
    Ok(())
}
