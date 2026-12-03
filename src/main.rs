#![forbid(unsafe_code)]

use std::fs::File;
use std::io;
use std::path::PathBuf;

use anyhow::Context;
use clap::Parser;
use rust_csv_task::{
    CsvAccountsWriter, GenericCsvStreamReader, MemoryStore, PaymentProcessingPipeline,
    PaymentsEngine,
};
use tracing_subscriber::EnvFilter;
use tracing_subscriber::filter::LevelFilter;

/// Applies a CSV of transactions to client accounts and prints the accounts as CSV.
#[derive(Parser)]
struct CliArgs {
    /// CSV file with the columns type, client, tx, amount.
    transactions_path: PathBuf,
}

fn main() -> anyhow::Result<()> {
    let log_filter = EnvFilter::builder()
        .with_default_directive(LevelFilter::WARN.into())
        .from_env_lossy();

    tracing_subscriber::fmt()
        .with_writer(io::stderr)
        .with_ansi(false)
        .with_env_filter(log_filter)
        .init();

    let cli_args = CliArgs::parse();
    let transactions_path = &cli_args.transactions_path;

    let transactions_file = File::open(transactions_path)
        .with_context(|| format!("cannot open {}", transactions_path.display()))?;

    let reader = GenericCsvStreamReader::new(transactions_file);
    let accounts_writer = CsvAccountsWriter::new(io::stdout().lock());
    let engine = PaymentsEngine::new(MemoryStore::default());
    PaymentProcessingPipeline::new(reader, accounts_writer, engine).run()?;
    Ok(())
}
