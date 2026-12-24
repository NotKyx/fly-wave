fn main() {
    println!("cargo:rerun-if-changed=src/connect/wire.proto");
    protobuf_codegen::Codegen::new()
        .pure()
        .include("src/connect")
        .input("src/connect/wire.proto")
        .cargo_out_dir("connect")
        .run_from_script();
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    // Windows N has no Media Foundation, which only plays the short videos
    // behind songs. Loaded when first used, the app opens without it.
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        for arg in ["/DELAYLOAD:mfplat.dll", "/DELAYLOAD:mfreadwrite.dll", "delayimp.lib"] {
            println!("cargo:rustc-link-arg-bins={arg}");
        }
    }
    let manifest = std::env::var("CARGO_MANIFEST_DIR").expect("manifest dir");
    let icon = std::path::Path::new(&manifest)
        .join("../../assets/flywave.ico")
        .canonicalize()
        .expect("assets/flywave.ico");
    println!("cargo:rerun-if-changed={}", icon.display());

    let mut res = winresource::WindowsResource::new();
    res.set_language(0x0409);
    res.set_icon(icon.to_str().expect("icon path"));
    res.set("ProductName", "Fly Wave");
    res.set("FileDescription", "Fly Wave");
    res.set("OriginalFilename", "FlyWave.exe");
    res.set("InternalName", "Fly Wave");
    res.set("CompanyName", "Fly Labs");
    res.set("LegalCopyright", "Copyright (c) 2026 Fly Labs");
    res.set("Comments", "Fly Wave - independent Spotify client");
    res.compile().expect("compile Windows resources");
}
