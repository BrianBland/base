#![doc = include_str!("../README.md")]

use std::{
    num::{NonZeroU64, NonZeroUsize},
    path::PathBuf,
    sync::{Arc, atomic::AtomicBool},
    thread,
};

use anyhow::Result;
use base_pq_aggregator::{Batch, Prover, Rpc, Run};
use clap::{Args, Parser, Subcommand};
use signal_hook::{
    consts::{SIGINT, SIGTERM},
    flag,
};

#[global_allocator]
static ALLOCATOR: allocator::Jemalloc = allocator::Jemalloc;

#[derive(Debug, Args)]
struct ProvingOptions {
    /// leanVM threads, including the dispatcher.
    #[arg(long)]
    threads: Option<NonZeroUsize>,
    /// Maximum signatures in each unmerged leaf proof.
    #[arg(long, default_value = "256")]
    max_signatures_per_proof: NonZeroUsize,
    /// Estimated memory ceiling in MiB for a leaf proof.
    #[arg(long, default_value = "4096")]
    memory_budget_mib: NonZeroUsize,
}

impl ProvingOptions {
    fn prover(&self) -> Result<Prover> {
        let threads = self
            .threads
            .or_else(|| thread::available_parallelism().ok())
            .map_or(1, NonZeroUsize::get);
        Prover::new(threads, self.max_signatures_per_proof.get(), self.memory_budget_mib.get())
    }
}

#[derive(Debug, Parser)]
#[command(about = "Measure off-path leanSPHINCS aggregation of Base L2 transactions")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Prove and store consecutive windows from an inclusive block range.
    ProveRange {
        #[arg(long)]
        rpc_url: String,
        #[arg(long)]
        from: u64,
        #[arg(long)]
        to: u64,
        #[arg(long)]
        window: NonZeroU64,
        #[arg(long, default_value = "pq-proofs")]
        out: PathBuf,
        #[command(flatten)]
        proving: ProvingOptions,
    },
    /// Follow the head and report throughput, lag, backlog and byte estimates.
    Follow {
        #[arg(long)]
        rpc_url: String,
        #[arg(long)]
        window_ms: NonZeroU64,
        #[arg(long)]
        blocks: Option<NonZeroU64>,
        #[arg(long)]
        out: Option<PathBuf>,
        #[command(flatten)]
        proving: ProvingOptions,
    },
    /// Re-verify a directory of stored windows, optionally against the L2 chain.
    Verify {
        #[arg(long)]
        dir: PathBuf,
        #[arg(long)]
        rpc_url: Option<String>,
    },
}

fn main() -> Result<()> {
    match Cli::parse().command {
        Command::ProveRange { rpc_url, from, to, window, out, proving } => Run::prove_range(
            &Rpc::new(rpc_url),
            &mut proving.prover()?,
            from,
            to,
            window.get(),
            &out,
        ),
        Command::Follow { rpc_url, window_ms, blocks, out, proving } => {
            let stop = Arc::new(AtomicBool::new(false));
            flag::register(SIGINT, Arc::clone(&stop))?;
            flag::register(SIGTERM, Arc::clone(&stop))?;
            let summary = Run::follow(
                &Rpc::new(rpc_url),
                &mut proving.prover()?,
                window_ms.get(),
                blocks.map(NonZeroU64::get),
                &stop,
                |window, batch, queue| {
                    if let Some(out) = &out {
                        batch.store(window, out)?;
                    }
                    let lag = batch
                        .lag_ms(window.timestamp_ms)
                        .map_or_else(|| "n/a".into(), |lag| lag.to_string());
                    println!("{} lag_ms={lag} queue_blocks={queue}", batch.metrics(window));
                    Ok(())
                },
            )?;
            println!("{summary}");
            Ok(())
        }
        Command::Verify { dir, rpc_url } => {
            let rpc = rpc_url.map(Rpc::new);
            let leaves = Batch::verify_dir(&dir, rpc.as_ref())?;
            println!("verified_proofs={leaves}");
            Ok(())
        }
    }
}
