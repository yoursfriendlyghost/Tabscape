fn main() {
    println!("cargo:rerun-if-changed=ui");
    println!("cargo:rerun-if-changed=build.rs");
    // Compile the UI, with the Windows 11 (Fluent) dark look for the Settings window
    let config = slint_build::CompilerConfiguration::new().with_style("fluent-dark".into());
    let ui = if std::env::var_os("CARGO_FEATURE_MINIMAL").is_some() { minimal_ui() } else { "ui/app.slint".into() };
    slint_build::compile_with_config(ui, config).expect("UI failed to compile");

    // Give Tabscape.exe its icon (skipped quietly if the Windows SDK's rc.exe isn't found)
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/app.ico");
        if let Err(e) = res.compile() {
            println!("cargo:warning=No exe icon (rc.exe not found): {e}");
        }
    }
}

/// The minimal build's UI: a copy of ui/ without the parts marked `//#cut ... //#end` (an
/// `//#else` part, written as `//~ ` lines, takes their place), without animations and shadows.
fn minimal_ui() -> std::path::PathBuf {
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let (ui, assets) = (out.join("ui"), out.join("assets"));
    std::fs::create_dir_all(&ui).unwrap();
    std::fs::create_dir_all(&assets).unwrap();
    for f in std::fs::read_dir("assets").unwrap().flatten() {
        let _ = std::fs::copy(f.path(), assets.join(f.file_name()));
    }
    for f in std::fs::read_dir("ui").unwrap().flatten() {
        let src = std::fs::read_to_string(f.path()).unwrap();
        let mut keep = String::new();
        let (mut state, mut depth) = (0, 0i32); // state: 0 normal, 1 cut, 2 else
        for line in src.lines() {
            let t = line.trim_start();
            if depth > 0 {
                depth += t.matches('{').count() as i32 - t.matches('}').count() as i32;
                continue;
            }
            match t {
                "//#cut" => state = 1,
                "//#else" => state = 2,
                "//#end" => state = 0,
                _ if state == 1 => {}
                _ if state == 2 => {
                    keep += &line.replacen("//~ ", "", 1);
                    keep.push('\n');
                }
                _ if t.starts_with("animate ") => depth = t.matches('{').count() as i32 - t.matches('}').count() as i32,
                _ if t.starts_with("drop-shadow-") => {}
                _ => {
                    keep += line;
                    keep.push('\n');
                }
            }
        }
        std::fs::write(ui.join(f.file_name()), keep).unwrap();
    }
    ui.join("app.slint")
}
