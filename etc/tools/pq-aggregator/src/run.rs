use std::{
    fmt,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, ensure};

use crate::{Batch, BlockHeader, Prover, Rpc, Window};

/// Ordered range and live window processing.
#[derive(Debug)]
pub struct Run;

impl Run {
    /// Fetch, prove, verify and store fixed-block-count windows in an inclusive range.
    pub fn prove_range(
        rpc: &Rpc,
        prover: &mut Prover,
        from: u64,
        to: u64,
        blocks_per_window: u64,
        out: &Path,
    ) -> Result<()> {
        ensure!(from <= to && blocks_per_window > 0, "require from <= to and a positive window");
        let mut start = from;
        let mut previous = None;
        loop {
            let end = start.saturating_add(blocks_per_window - 1).min(to);
            let mut window = Window::default();
            for number in start..=end {
                let head = rpc.header(number)?;
                Self::check_continuity(previous.as_ref(), &head)?;
                window.push(rpc, &head)?;
                previous = Some(head);
            }
            let batch = prover.prove(&window)?;
            batch.store(&window, out)?;
            println!("{}", batch.metrics(&window));
            if end == to {
                return Ok(());
            }
            start = end + 1;
        }
    }

    /// Consume canonical blocks from the current head and emit finished chain-time windows in order.
    pub fn follow(
        rpc: &Rpc,
        prover: &mut Prover,
        window_ms: u64,
        limit: Option<u64>,
        stop: &AtomicBool,
        mut emit: impl FnMut(&Window, &Batch, u64) -> Result<()>,
    ) -> Result<Summary> {
        ensure!(window_ms > 0 && limit != Some(0), "window-ms and blocks must be positive");
        let started = Instant::now();
        let mut summary = Summary::default();
        if stop.load(Ordering::Relaxed) {
            return Ok(summary);
        }
        let mut head = rpc.head()?;
        let mut next = head;
        let mut previous = None;
        let mut window = Window::default();
        let mut origin_ms = None;
        let mut bucket = 0;
        let mut received = 0;
        while !stop.load(Ordering::Relaxed) && limit != Some(received) {
            if next > head {
                head = rpc.head()?;
                if next > head {
                    thread::sleep(Duration::from_millis(100));
                    continue;
                }
            }
            let header = rpc.header(next)?;
            Self::check_continuity(previous.as_ref(), &header)?;
            let origin = *origin_ms.get_or_insert(header.timestamp_ms);
            let next_bucket = (header.timestamp_ms - origin) / window_ms;
            if next_bucket != bucket {
                head = Self::finish(rpc, prover, &window, &mut summary, &mut emit)?;
                window = Window::default();
                bucket = next_bucket;
            }
            if stop.load(Ordering::Relaxed) {
                break;
            }
            window.push(rpc, &header)?;
            previous = Some(header);
            received += 1;
            next = next.checked_add(1).context("next block number overflow")?;
        }
        if !window.blocks.is_empty() {
            Self::finish(rpc, prover, &window, &mut summary, &mut emit)?;
        }
        summary.elapsed = started.elapsed();
        summary.lags.sort_unstable();
        Ok(summary)
    }

    fn check_continuity(previous: Option<&BlockHeader>, header: &BlockHeader) -> Result<()> {
        if let Some(previous) = previous {
            ensure!(
                header.parent_hash == previous.id.hash,
                "chain reorg or parent mismatch at block {}",
                header.id.number
            );
            ensure!(
                header.timestamp_ms >= previous.timestamp_ms,
                "block {} has a decreasing timestamp",
                header.id.number
            );
        }
        Ok(())
    }

    fn finish(
        rpc: &Rpc,
        prover: &mut Prover,
        window: &Window,
        summary: &mut Summary,
        emit: &mut impl FnMut(&Window, &Batch, u64) -> Result<()>,
    ) -> Result<u64> {
        let batch = prover.prove(window)?;
        let head = rpc.head()?;
        let last = window.blocks.last().context("follow window has no blocks")?;
        let queue = head.saturating_sub(last.number);
        summary.record(window, &batch, queue);
        emit(window, &batch, queue)?;
        Ok(head)
    }
}

/// End-of-run totals for completed follow windows.
#[derive(Debug, Default)]
pub struct Summary {
    /// Windows processed, including proofless windows.
    pub windows: usize,
    /// Number of aggregated signature witnesses.
    pub signatures: usize,
    transactions: usize,
    affected_transactions: usize,
    raw_bytes: usize,
    affected_bytes: usize,
    signature_bytes: usize,
    proof_bytes: usize,
    claims_bytes: usize,
    lags: Vec<i128>,
    queue_first: u64,
    queue_last: u64,
    queue_peak: u64,
    queue_nondecreasing: usize,
    queue_streak_first: u64,
    elapsed: Duration,
}

impl Summary {
    fn record(&mut self, window: &Window, batch: &Batch, queue: u64) {
        if self.windows == 0 {
            self.queue_first = queue;
        }
        self.queue_nondecreasing = if self.windows == 0 || queue < self.queue_last {
            self.queue_streak_first = queue;
            1
        } else {
            self.queue_nondecreasing + 1
        };
        self.queue_last = queue;
        self.queue_peak = self.queue_peak.max(queue);
        self.windows += 1;
        self.signatures += window.witnesses.len();
        self.transactions += window.transactions;
        self.affected_transactions += window.affected_transactions;
        self.raw_bytes += window.raw_bytes;
        self.affected_bytes += window.affected_bytes;
        self.signature_bytes += window.signature_bytes();
        self.proof_bytes += batch.proof_bytes();
        self.claims_bytes += batch.claims_bytes();
        self.lags.extend(batch.lag_ms(window.timestamp_ms));
    }

    fn percentile(&self, percentile: usize) -> String {
        if self.lags.is_empty() {
            return "n/a".into();
        }
        let rank = (self.lags.len() * percentile).div_ceil(100);
        self.lags[rank - 1].to_string()
    }

    fn mean(bytes: usize, transactions: usize) -> String {
        if transactions == 0 {
            "n/a".into()
        } else {
            format!("{:.2}", bytes as f64 / transactions as f64)
        }
    }
}

impl fmt::Display for Summary {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let seconds = self.elapsed.as_secs_f64();
        let rate = if seconds > 0.0 { self.signatures as f64 / seconds } else { 0.0 };
        let queue_growing =
            self.queue_nondecreasing >= 3 && self.queue_last > self.queue_streak_first;
        write!(
            f,
            "summary windows={} signatures={} signatures_per_second={rate:.3} lag_p50_ms={} lag_p90_ms={} lag_p99_ms={} lag_max_ms={} queue_first={} queue_last={} queue_peak={} queue_growing={queue_growing} signature_bytes={} proof_bytes={} claims_bytes={} raw_l1_bytes_per_tx={} aggregated_l1_bytes_per_tx={} raw_l1_bytes_per_affected_tx={} aggregated_l1_bytes_per_affected_tx={}",
            self.windows,
            self.signatures,
            self.percentile(50),
            self.percentile(90),
            self.percentile(99),
            self.percentile(100),
            self.queue_first,
            self.queue_last,
            self.queue_peak,
            self.signature_bytes,
            self.proof_bytes,
            self.claims_bytes,
            Self::mean(self.raw_bytes, self.transactions),
            Self::mean(self.raw_bytes - self.signature_bytes + self.proof_bytes, self.transactions),
            Self::mean(self.affected_bytes, self.affected_transactions),
            Self::mean(
                self.affected_bytes - self.signature_bytes + self.proof_bytes,
                self.affected_transactions
            )
        )
    }
}

#[cfg(test)]
mod tests {
    use std::{
        io::{BufRead, BufReader, Read, Write},
        net::TcpListener,
        thread,
        time::{SystemTime, UNIX_EPOCH},
    };

    use alloy_eips::Encodable2718;
    use alloy_primitives::{Bytes, keccak256};
    use anyhow::bail;
    use base_common_consensus::{TxBase, TxBaseSigned};
    use base_common_pq::{PqScheme, PqSigner};
    use serde_json::{Value, json};

    use super::*;

    #[test]
    fn follows_rpc_chain_time_and_skips_proofless_windows() -> Result<()> {
        let signer = PqSigner::from_seed(PqScheme::LeanSphincs, [46; 32]);
        let tx = TxBase { sender: Some(signer.address()), ..Default::default() };
        let auth = [
            signer.scheme().authenticator().as_slice(),
            signer.public_key(),
            &signer.sign(&tx.sender_signature_hash()),
        ]
        .concat();
        let raw = Bytes::from(TxBaseSigned::new(tx, auth.into(), Bytes::new()).encoded_2718());
        let hash = keccak256(&raw);
        let output = tempfile::tempdir()?;
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let url = format!("http://{}", listener.local_addr()?);
        let server = thread::spawn(move || -> Result<()> {
            let mut heads = [4, 6, 6].into_iter();
            for connection in listener.incoming() {
                let mut connection = connection?;
                let mut reader = BufReader::new(&mut connection);
                let mut length = 0;
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line)? == 0 {
                        return Ok(());
                    }
                    if line == "\r\n" {
                        break;
                    }
                    if let Some((name, value)) = line.split_once(':')
                        && name.eq_ignore_ascii_case("content-length")
                    {
                        length = value.trim().parse()?;
                    }
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body)?;
                let request: Value = serde_json::from_slice(&body)?;
                if request["method"] == "stop" {
                    return Ok(());
                }
                let response = if let Some(requests) = request.as_array() {
                    ensure!(
                        requests.len() == 1
                            && requests[0]["method"] == "eth_getRawTransactionByBlockHashAndIndex"
                    );
                    ensure!(requests[0]["params"] == json!([format!("0x{:064x}", 6), "0x0"]));
                    json!([{"jsonrpc": "2.0", "id": requests[0]["id"], "result": raw}])
                } else {
                    let result = match request["method"].as_str() {
                        Some("eth_blockNumber") => {
                            json!(format!("{:#x}", heads.next().unwrap_or(6)))
                        }
                        Some("eth_getBlockByNumber") => {
                            let number = Rpc::quantity(request["params"][0].as_str().unwrap())?;
                            let timestamp_ms = 100_000 + (number - 4) * 100;
                            json!({"number": format!("{number:#x}"), "timestamp": "0x64",
                                "timestampMs": format!("{timestamp_ms:#x}"),
                                "hash": format!("0x{number:064x}"), "parentHash": format!("0x{:064x}", number-1),
                                "transactions": if number == 6 { vec![hash] } else { vec![] }})
                        }
                        other => bail!("unexpected mock RPC method {other:?}"),
                    };
                    json!({"jsonrpc": "2.0", "id": request["id"], "result": result})
                };
                let body = response.to_string();
                write!(
                    connection,
                    "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                )?;
            }
            Ok(())
        });
        let rpc = Rpc::new(url);
        let mut prover = Prover::new(1, 1, 1024)?;
        let mut produced = Vec::new();
        let before = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis() as i128;
        let summary = Run::follow(
            &rpc,
            &mut prover,
            200,
            Some(3),
            &AtomicBool::new(false),
            |window, batch, queue| {
                produced.push((
                    window.range(),
                    batch.leaves.len(),
                    queue,
                    batch.lag_ms(window.timestamp_ms),
                ));
                batch.store(window, output.path())?;
                Ok(())
            },
        );
        let after = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis() as i128;
        let verification = Batch::verify_dir(output.path(), Some(&rpc));
        let _ = rpc.call::<Value>("stop", json!([]));
        server.join().unwrap()?;
        let summary = summary?;
        assert_eq!(verification?, 1);
        assert_eq!(produced[0], ("4-5".to_string(), 0, 1, None));
        let (range, leaves, queue, lag) = &produced[1];
        assert_eq!((range.as_str(), *leaves, *queue), ("6-6", 1, 0));
        assert!((before - 100_200..=after - 100_200).contains(&lag.unwrap()));
        assert_eq!(summary.windows, 2);
        assert_eq!(summary.signatures, 1);
        Ok(())
    }
}
