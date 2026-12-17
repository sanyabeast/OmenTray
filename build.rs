/// The commit this is built from, with a plus if the code has changed since; goes to the log.
fn commit() -> Option<String> {
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git").args(args).output().ok().filter(|o| o.status.success())?;
        String::from_utf8(out.stdout).ok()
    };
    let changed = !git(&["status", "--porcelain", "--", "src", "Cargo.toml", "Cargo.lock"])?.trim().is_empty();
    Some(format!("{}{}", git(&["rev-parse", "--short", "HEAD"])?.trim(), if changed { "+" } else { "" }))
}

fn main() {
    for path in ["src", "Cargo.toml", "Cargo.lock", ".git/logs/HEAD"] {
        println!("cargo:rerun-if-changed={path}");
    }
    println!("cargo:rustc-env=COMMIT={}", commit().unwrap_or("unknown".into()));
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/app.ico");
    // The BIOS interface needs administrator rights, so ask for them in the exe manifest.
    // Applied to the exe only: `cargo test` still runs without elevation.
    println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
    println!("cargo:rustc-link-arg-bins=/MANIFESTUAC:level='requireAdministrator' uiAccess='false'");
    winresource::WindowsResource::new().set_icon("assets/app.ico").compile().expect("exe icon");
}
