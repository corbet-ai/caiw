// SPDX-License-Identifier: LGPL-3.0-only WITH LGPL-3.0-linking-exception
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(
    name = "caiw",
    version,
    about = "Weights for the cai family: declared model-weight sets, formats, digests and pointers",
    arg_required_else_help = true
)]
struct Args {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// List the declared weight sets in a store
    List {
        /// Store root directory (always declared by the caller)
        #[arg(long)]
        store: PathBuf,
        /// Machine-readable JSON output
        #[arg(long)]
        json: bool,
    },
    /// Verify the payload files of one set or of every set in a store
    Check {
        /// Store root directory (always declared by the caller)
        #[arg(long)]
        store: PathBuf,
        /// Only check this set id
        #[arg(long)]
        set: Option<String>,
        /// Machine-readable JSON output
        #[arg(long)]
        json: bool,
    },
    /// Register an existing weight-set directory in a store
    Add {
        /// Store root directory (created if missing)
        #[arg(long)]
        store: PathBuf,
        /// Existing weight-set directory to copy in
        #[arg(long)]
        from: PathBuf,
        /// Replace an existing destination
        #[arg(long)]
        force: bool,
    },
    /// Show the declared fields of one set
    Info {
        /// Store root directory (always declared by the caller)
        #[arg(long)]
        store: PathBuf,
        /// Set id
        #[arg(long)]
        set: String,
        /// Machine-readable JSON output
        #[arg(long)]
        json: bool,
    },
}

fn main() -> ExitCode {
    let args = Args::parse();
    let result = match args.command {
        Command::List { store, json } => caiw::cli::list(&store, json),
        Command::Check { store, set, json } => caiw::cli::check(&store, set.as_deref(), json),
        Command::Add { store, from, force } => caiw::cli::add(&store, &from, force),
        Command::Info { store, set, json } => caiw::cli::info(&store, &set, json),
    };
    match result {
        Ok(code) => ExitCode::from(code as u8),
        Err(err) => {
            eprintln!("caiw: {err:#}");
            ExitCode::FAILURE
        }
    }
}
