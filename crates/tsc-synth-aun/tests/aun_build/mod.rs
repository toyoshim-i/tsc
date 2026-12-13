//! Runs the Aun compiler of the `third_party/aun` submodule.

use std::path::{Path, PathBuf};
use std::process::Command;

pub fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Compiles `source` into a directory of this test run and returns that directory. Always
/// rebuilds, compiler included, so a stale artifact can never pass for the current sources.
pub fn aun_build(source: &Path, out_name: &str, flags: &[&str]) -> PathBuf {
    let aun = repo_root().join("third_party/aun");
    let status = Command::new(env!("CARGO"))
        .args(["build", "--release", "-p", "aun-cli", "--manifest-path"])
        .arg(aun.join("Cargo.toml"))
        .args(["--target-dir".as_ref(), aun.join("target").as_os_str()])
        .status()
        .expect("failed to run cargo for aun-cli");
    assert!(status.success(), "building aun-cli failed");

    let out = Path::new(env!("CARGO_TARGET_TMPDIR")).join(out_name);
    let status = Command::new(aun.join("target/release/aun"))
        .args(["build", "--release"])
        .args(flags)
        .arg(source)
        .arg("-o")
        .arg(&out)
        .status()
        .expect("failed to run aun");
    assert!(status.success(), "aun build of {} failed", source.display());
    out
}
