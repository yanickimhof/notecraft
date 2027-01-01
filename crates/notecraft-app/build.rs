// A build script that cannot do its job should stop the build: unwrap is the right tool here.
#![allow(clippy::unwrap_used)]
//! Renders the application icon from `assets/icon.svg` (workspace root) into
//! PNG (window icon) and ICNS (macOS bundle) files in OUT_DIR.

use std::path::PathBuf;

/// Apple's icon grid: the rounded square covers 824 of 1024 px, the rest stays transparent.
/// An icon drawn edge to edge looks larger than its neighbours in the Dock and in Cmd+Tab.
const MAC_BODY: f32 = 824.0 / 1024.0;

fn render(tree: &resvg::usvg::Tree, size: u32, body: f32) -> Vec<u8> {
    let mut pixmap = resvg::tiny_skia::Pixmap::new(size, size).expect("pixmap");
    let s = body * size as f32 / tree.size().width();
    let margin = (1.0 - body) * size as f32 / 2.0;
    let place = resvg::tiny_skia::Transform::from_row(s, 0.0, 0.0, s, margin, margin);
    resvg::render(tree, place, &mut pixmap.as_mut());
    pixmap.encode_png().expect("png")
}

fn main() {
    let commit = std::process::Command::new("git")
        .args(["rev-parse", "--short", "HEAD"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_else(|| "unknown".into());
    // "+" marks a build with changes that are not committed, so a test build is not taken for the release
    let changed = std::process::Command::new("git")
        .args(["status", "--porcelain", "--untracked-files=no"])
        .output()
        .is_ok_and(|o| o.status.success() && !o.stdout.is_empty());
    let mark = if changed { "+" } else { "" };
    println!("cargo:rustc-env=NOTECRAFT_COMMIT={commit}{mark}");
    // the commit shown in Settings, About must follow new commits: HEAD itself only names the branch, so
    // watch the branch file too (or packed-refs once git has packed it); a missing file would rebuild every time
    println!("cargo:rerun-if-changed=../../.git/HEAD");
    let git_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("../../.git");
    if let Ok(head) = std::fs::read_to_string(git_dir.join("HEAD")) {
        if let Some(reference) = head.strip_prefix("ref: ") {
            let branch = format!(".git/{}", reference.trim());
            if git_dir.join("..").join(&branch).exists() {
                println!("cargo:rerun-if-changed=../../{branch}");
            }
        }
    }
    if git_dir.join("packed-refs").exists() {
        println!("cargo:rerun-if-changed=../../.git/packed-refs");
    }
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let svg_path = manifest.join("../../assets/icon.svg");
    println!("cargo:rerun-if-changed={}", svg_path.display());
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let data = std::fs::read(&svg_path).expect("assets/icon.svg is missing");
    let tree =
        resvg::usvg::Tree::from_data(&data, &resvg::usvg::Options::default(), &Default::default()).expect("valid svg");
    // the window icon is what macOS shows in the Dock while the app runs; other systems use the full square
    let macos = std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "macos");
    let window_body = if macos { MAC_BODY } else { 1.0 };
    std::fs::write(out.join("icon-256.png"), render(&tree, 256, window_body)).unwrap();
    let mut family = icns::IconFamily::new();
    for size in [16u32, 32, 64, 128, 256, 512, 1024] {
        let png = render(&tree, size, MAC_BODY);
        let image = icns::Image::read_png(std::io::Cursor::new(png)).expect("decode png");
        family.add_icon(&image).expect("add icon");
    }
    let mut f = std::fs::File::create(out.join("NoteCraft.icns")).unwrap();
    family.write(&mut f).unwrap();
}
