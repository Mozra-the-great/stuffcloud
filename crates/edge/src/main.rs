//! `stuffcloud-edge`: see `stuffcloud_edge::cli` for the commands.

use std::process::ExitCode;

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let code = stuffcloud_edge::cli::run(
        &arguments,
        &|name| std::env::var(name).ok(),
        &mut std::io::stderr(),
    );
    ExitCode::from(code)
}
