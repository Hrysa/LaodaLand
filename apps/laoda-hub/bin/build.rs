use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

fn npm(frontend: &Path, args: &[&str], out_dir: &Path) {
    let mut command = if cfg!(windows) {
        let mut command = Command::new("cmd");
        command.args(["/d", "/c", "npm.cmd"]);
        command
    } else {
        Command::new("npm")
    };
    let status = command
        .args(args)
        .current_dir(frontend)
        .env("LAODA_HUB_FRONTEND_OUT_DIR", out_dir)
        .status()
        .expect("could not run npm; install Node.js and npm before building laoda-hub");
    assert!(status.success(), "npm {} failed: {status}", args.join(" "));
}

fn main() {
    let frontend = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("../frontend");
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let dist = out_dir.join("frontend-dist");
    for name in [
        "src",
        "package.json",
        "package-lock.json",
        "vite.config.js",
        "index.html",
        "app.html",
        "chat.html",
        "home.html",
        "proxy.html",
        "settings.html",
        "../../../docs/design/universal-language-v2-ios/universal.css",
    ] {
        println!("cargo:rerun-if-changed={}", frontend.join(name).display());
    }

    // Install locked dependencies only when missing or the package inputs change.
    let lock = fs::read(frontend.join("package-lock.json")).expect("frontend package lock");
    let package = fs::read(frontend.join("package.json")).expect("frontend package manifest");
    let stamp = frontend.join("node_modules/.laoda-hub-dependencies");
    let mut dependencies = lock;
    dependencies.push(0);
    dependencies.extend(package);
    if !frontend.join("node_modules/vite/package.json").is_file()
        || fs::read(&stamp).ok().as_ref() != Some(&dependencies)
    {
        npm(
            &frontend,
            &["ci", "--include=dev", "--no-audit", "--no-fund"],
            &dist,
        );
        fs::write(&stamp, dependencies).expect("frontend dependency stamp");
    }
    npm(&frontend, &["run", "build"], &dist);

    assert!(
        dist.join("app.html").is_file(),
        "frontend build did not produce app.html"
    );
    let mut names = vec!["app.html".to_string()];
    for entry in fs::read_dir(dist.join("assets")).expect("frontend build did not produce assets") {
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
        source.push_str(&format!("        {name:?} => Some(({mime:?}, include_bytes!(concat!(env!(\"OUT_DIR\"), \"/frontend-dist/{name}\")))),\n"));
    }
    source.push_str("        _ => None,\n    }\n}\n");
    fs::write(out_dir.join("preview_assets.rs"), source).unwrap();
}
