use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-env-changed=TUXEDO_RELEASE");
    println!("cargo:rerun-if-env-changed=TUXEDO_COMMIT");
    println!("cargo:rerun-if-env-changed=GITHUB_SHA");

    let release = env::var("TUXEDO_RELEASE").as_deref() == Ok("1");
    let base = env::var("CARGO_PKG_VERSION").expect("CARGO_PKG_VERSION is set by Cargo");
    let version = if release {
        base.clone()
    } else {
        format!("{base}-dev-{}", build_commit())
    };
    let channel = if release { "release" } else { "dev" };

    println!("cargo:rustc-env=TUXEDO_VERSION={version}");
    println!("cargo:rustc-env=TUXEDO_BUILD_CHANNEL={channel}");

    // Re-run when HEAD or the current branch ref changes so a new commit gets
    // a new embedded suffix even when no Rust source changed.
    if let Some(git_dir) = git_output(&["rev-parse", "--absolute-git-dir"]) {
        let git_dir = PathBuf::from(git_dir);
        watch(git_dir.join("HEAD"));
        watch(git_dir.join("packed-refs"));
        if let Some(ref_name) = git_output(&["symbolic-ref", "--quiet", "HEAD"]) {
            watch(git_dir.join(ref_name));
        }
    }
}

fn build_commit() -> String {
    if let Ok(commit) = env::var("TUXEDO_COMMIT") {
        return short_commit(&commit);
    }
    if let Some(commit) = git_output(&["rev-parse", "--short=7", "HEAD"]) {
        return short_commit(&commit);
    }
    if let Ok(commit) = env::var("GITHUB_SHA") {
        return short_commit(&commit);
    }
    "unknown".to_string()
}

fn short_commit(commit: &str) -> String {
    let commit = commit.trim();
    if commit.len() >= 7 && commit.as_bytes()[..7].iter().all(u8::is_ascii_hexdigit) {
        commit[..7].to_string()
    } else {
        "unknown".to_string()
    }
}

fn git_output(args: &[&str]) -> Option<String> {
    let output = Command::new("git").args(args).output().ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8(output.stdout).ok()?;
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_string())
}

fn watch(path: PathBuf) {
    if path.exists() {
        println!("cargo:rerun-if-changed={}", path.display());
    }
}
