fn main() {
    // The unoptimized daemon exceeds Apple's compact-unwind offset limit.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos")
        && std::env::var("PROFILE").as_deref() == Ok("debug")
    {
        println!("cargo:rustc-link-arg=-Wl,-no_compact_unwind");
    }

    let manifest = toml_edit::ImDocument::parse(include_str!("../newvim/Cargo.toml"))
        .expect("valid NewVim manifest");
    let version = manifest["package"]["version"]
        .as_str()
        .expect("NewVim package version");
    println!("cargo:rustc-env=NEWVIM_PKG_VERSION={version}");
}
