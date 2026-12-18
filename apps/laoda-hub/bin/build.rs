use std::{env, fs, path::PathBuf};

fn main() {
    let dist = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("../frontend/dist");
    println!("cargo:rerun-if-changed={}", dist.display());
    let mut names = vec!["app.html".to_string()];
    if dist.join("app.html").is_file() {
        let assets = dist.join("assets");
        for entry in
            fs::read_dir(&assets).expect("frontend/dist/assets is missing; run npm run build")
        {
            let entry = entry.expect("frontend asset");
            if entry.file_type().expect("frontend asset type").is_file() {
                let name = entry
                    .file_name()
                    .into_string()
                    .expect("UTF-8 frontend asset name");
                assert!(
                    name.bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"_.-".contains(&c))
                );
                if name.ends_with(".css") || name.ends_with(".js") || name.ends_with(".png") {
                    names.push(format!("assets/{name}"));
                }
            }
        }
    } else {
        names.clear(); // Rust-only builds keep the legacy UI; the preview is opt-in via an npm build.
    }
    names.sort();
    let mut source = String::from(
        "fn preview_asset(name: &str) -> Option<(&'static str, &'static [u8])> {\n    match name {\n",
    );
    for name in names {
        let mime = if name.ends_with(".html") {
            "text/html; charset=utf-8"
        } else if name.ends_with(".css") {
            "text/css; charset=utf-8"
        } else if name.ends_with(".png") {
            "image/png"
        } else {
            "text/javascript; charset=utf-8"
        };
        source.push_str(&format!("        {name:?} => Some(({mime:?}, include_bytes!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/../frontend/dist/{name}\")))),\n"));
    }
    source.push_str("        _ => None,\n    }\n}\n");
    fs::write(
        PathBuf::from(env::var("OUT_DIR").unwrap()).join("preview_assets.rs"),
        source,
    )
    .unwrap();
}
