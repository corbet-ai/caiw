// SPDX-License-Identifier: LGPL-3.0-only WITH LGPL-3.0-linking-exception
use clap::Parser;

#[derive(Parser)]
#[command(
    name = "caiw",
    version,
    about = "Weights for the cai family: declared model-weight sets, formats, digests and pointers",
    arg_required_else_help = true
)]
struct Args {}

fn main() {
    let _args = Args::parse();
}
