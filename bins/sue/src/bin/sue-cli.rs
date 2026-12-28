//! `sue-cli`: Sue for a terminal. The same program as `sue`, built as a
//! console program on every system, so --self-check, --snapshot and
//! --version print where they were run (on Windows, `sue` has no console).
//!
//! It also has the tools that only make sense in a terminal: `clip dump`
//! and `clip diff` for Clip Studio files and `mcp` for a local agent.

use std::process::ExitCode;

#[path = "sue-cli/clip.rs"]
mod clip;

#[cfg(not(target_arch = "wasm32"))]
#[path = "sue-cli/live.rs"]
mod live;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.split_first() {
        #[cfg(not(target_arch = "wasm32"))]
        Some((first, rest)) if first == "mcp" => sue::mcp_cli(rest),
        #[cfg(not(target_arch = "wasm32"))]
        Some((first, rest)) if first == "avatar-live" => live::run(rest),
        Some((first, rest)) if first == "clip" => clip::run(rest),
        Some((first, [])) if first == "--help" || first == "-h" => {
            let code = sue::cli(&args);
            println!("\n{}", clip::USAGE);
            #[cfg(not(target_arch = "wasm32"))]
            println!("{}", live::USAGE);
            #[cfg(not(target_arch = "wasm32"))]
            println!(
                "  mcp --workspace <folder> [--cpu]  Start a private stdio session for a local agent"
            );
            code
        }
        _ => sue::cli(&args),
    }
}
