#![doc = include_str!("../README.md")]

use std::process::ExitCode;

use base_pq::{Cli, Command};
use clap::Parser;
use serde_json::json;

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    let e2e = matches!(cli.command, Command::E2e { .. });
    match cli.run().await {
        Ok(Some(value)) => {
            println!("{value}");
            if value["status"] == "failed" { ExitCode::FAILURE } else { ExitCode::SUCCESS }
        }
        Ok(None) => ExitCode::SUCCESS,
        Err(error) => {
            if e2e {
                eprintln!("{error:#}");
            } else {
                println!("{}", json!({"error": format!("{error:#}")}));
            }
            ExitCode::FAILURE
        }
    }
}
