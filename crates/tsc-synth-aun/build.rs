use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    // The AArch64 core links natively on AArch64 macOS and Linux (see src/lib.rs).
    let target = |key: &str| env::var(key).unwrap();
    let target_os = target("CARGO_CFG_TARGET_OS");
    let target_arch = target("CARGO_CFG_TARGET_ARCH");
    let (aun_format, is_macos) = match (target_os.as_str(), target_arch.as_str()) {
        ("macos", "aarch64") => ("darwin-s", true),
        ("linux", "aarch64") => ("elf-s", false),
        _ => {
            println!("cargo:rerun-if-changed=build.rs");
            return;
        }
    };

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let repo_root = manifest_dir.parent().unwrap().parent().unwrap();
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());

    let aun_dir = repo_root.join("aun");
    for file in [
        "synth/mod.aun",
        "synth/tables.aun",
        "synth/math.aun",
        "synth/core.aun",
        "synth/midi.aun",
        "macos_aarch64.aun",
    ] {
        println!(
            "cargo:rerun-if-changed={}",
            aun_dir.join(file).display()
        );
    }

    let aun_bin = repo_root
        .join("third_party/aun/target/release/aun");
    if !aun_bin.exists() {
        let status = Command::new("cargo")
            .args([
                "build",
                "--release",
                "--manifest-path",
                repo_root.join("third_party/aun/Cargo.toml").to_str().unwrap(),
                "-p",
                "aun-cli",
            ])
            .status()
            .expect("failed to build aun-cli");
        assert!(status.success(), "building aun-cli failed");
    }

    let aun_out = out_dir.join("aun_build");
    fs::create_dir_all(&aun_out).unwrap();

    let status = Command::new(&aun_bin)
        .args([
            "build",
            "--release",
            "--format",
            aun_format,
            "--context",
            aun_dir.join("macos_aarch64.aun").to_str().unwrap(),
            "-o",
            aun_out.to_str().unwrap(),
        ])
        .status()
        .expect("failed to invoke aun compiler");
    assert!(status.success(), "aun build failed");

    let header_path = aun_out.join("macos_aarch64.h");
    let header = fs::read_to_string(&header_path).expect("read generated .h");
    let state_size: usize = header
        .lines()
        .find_map(|line| {
            let rest = line.strip_prefix("#define AUN_STATE_SIZE ")?;
            rest.trim().trim_end_matches('u').parse::<usize>().ok()
        })
        .expect("parse AUN_STATE_SIZE from generated header");

    fs::write(
        out_dir.join("aun_state_size.rs"),
        format!("pub const AUN_STATE_SIZE: usize = {state_size};\n"),
    )
    .unwrap();

    let asm_path = aun_out.join("macos_aarch64.s");
    let obj_path = out_dir.join("tsc_aun.o");
    let lib_path = out_dir.join("libtsc_aun.a");

    let status = if is_macos {
        Command::new("clang")
            .args([
                "-arch",
                "arm64",
                "-c",
                asm_path.to_str().unwrap(),
                "-o",
                obj_path.to_str().unwrap(),
            ])
            .status()
            .expect("failed to run clang")
    } else {
        let cc = env::var("CC").unwrap_or_else(|_| "cc".to_string());
        Command::new(cc)
            .args(["-c", asm_path.to_str().unwrap(), "-o", obj_path.to_str().unwrap()])
            .status()
            .expect("failed to run cc")
    };
    assert!(status.success(), "assemble failed");

    let status = Command::new("ar")
        .args([
            "rcs",
            lib_path.to_str().unwrap(),
            obj_path.to_str().unwrap(),
        ])
        .status()
        .expect("failed to run ar");
    assert!(status.success(), "ar failed");

    println!("cargo:rustc-link-search=native={}", out_dir.display());
    println!("cargo:rustc-link-lib=static=tsc_aun");
}
