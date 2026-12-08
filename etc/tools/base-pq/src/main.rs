#![doc = include_str!("../README.md")]

use std::process::ExitCode;

use base_pq::{Cli, Command};
use clap::Parser;
use serde_json::json;

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    let json_lines = matches!(cli.command, Command::E2e { .. } | Command::Tripwire { .. });
    match cli.run().await {
        Ok(Some(value)) => {
            println!("{value}");
            if value["status"] == "failed" { ExitCode::FAILURE } else { ExitCode::SUCCESS }
        }
        Ok(None) => ExitCode::SUCCESS,
        Err(error) => {
            if json_lines {
                eprintln!("{error:#}");
            } else {
                println!("{}", json!({"error": format!("{error:#}")}));
            }
            ExitCode::FAILURE
        }
    }
}
