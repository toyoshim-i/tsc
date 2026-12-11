//! Convert a TSC-16 VST/Web `.tscbank` JSON file into a packed M-VAVE FM-1 `TSC16.BNK` image.
//!
//! Usage:
//!   cargo run --release -p tsc-ui --bin tscbank2bnk -- <input.tscbank> [output/TSC16.BNK]

use std::env;
use std::fs;
use std::path::PathBuf;
use std::process;
use tsc_ui::bank::PatchSet;

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() < 2 || args.len() > 3 || args[1] == "-h" || args[1] == "--help" {
        eprintln!("Usage: tscbank2bnk <input.tscbank> [output.bnk]");
        process::exit(if args.len() < 2 { 1 } else { 0 });
    }

    let in_path = PathBuf::from(&args[1]);
    let out_path = if args.len() == 3 {
        PathBuf::from(&args[2])
    } else {
        in_path.with_file_name("TSC16.BNK")
    };

    let json = match fs::read_to_string(&in_path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error: failed to read {}: {e}", in_path.display());
            process::exit(1);
        }
    };

    let bank: PatchSet = match serde_json::from_str(&json) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("error: failed to parse {}: {e}", in_path.display());
            process::exit(1);
        }
    };

    let (bytes, packed) = bank.to_fm1_bnk_bytes();
    if let Err(e) = fs::write(&out_path, &bytes) {
        eprintln!("error: failed to write {}: {e}", out_path.display());
        process::exit(1);
    }

    let populated = bank.patches.iter().take(64).filter(|p| p.is_some()).count();
    println!(
        "Wrote {} ({} bytes): {} patches ({} hw slots), {} samples, {} / 262144 B PCM",
        out_path.display(),
        bytes.len(),
        populated,
        packed.used_patches,
        packed.used_samples,
        packed.used_pcm_bytes,
    );
    if packed.overflow_pcm || packed.overflow_samples || packed.overflow_patches {
        eprintln!(
            "WARNING: bank overflow (pcm={}, samples={}, patches={})",
            packed.overflow_pcm, packed.overflow_samples, packed.overflow_patches
        );
    }
}
