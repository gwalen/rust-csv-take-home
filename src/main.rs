#![forbid(unsafe_code)]

use std::fs::File;
use std::io;
use std::path::PathBuf;

use anyhow::Context;
use clap::{Parser, ValueEnum};
use rust_csv_task::{
    CsvAccountsWriter, FileOptimizedCsvReader, GenericCsvStreamReader, MemoryStore,
    PaymentProcessingPipeline, PaymentsEngine,
};
use tracing_subscriber::EnvFilter;
use tracing_subscriber::filter::LevelFilter;

/// Applies a CSV of transactions to client accounts and prints the accounts as CSV.
#[derive(Parser)]
struct CliArgs {
    /// CSV file with the columns type, client, tx, amount.
    transactions_path: PathBuf,

    /// How the file is read and which deposits are kept in memory.
    #[arg(long, value_enum, default_value_t = ProcessingMode::Basic)]
    mode: ProcessingMode,
}

#[derive(Clone, Copy, ValueEnum)]
enum ProcessingMode {
    /// Read the file once and keep every deposit.
    Basic,
    /// Read the file twice and keep only the deposits that are disputed later.
    TwoPass,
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
    let accounts_writer = CsvAccountsWriter::new(io::stdout().lock());
    match cli_args.mode {
        ProcessingMode::Basic => {
            let transactions_file = File::open(transactions_path)
                .with_context(|| format!("cannot open {}", transactions_path.display()))?;

            let reader = GenericCsvStreamReader::new(transactions_file);
            let engine = PaymentsEngine::new(MemoryStore::default());
            PaymentProcessingPipeline::new(reader, accounts_writer, engine).run()?;
        }
        ProcessingMode::TwoPass => {
            let reader = FileOptimizedCsvReader::open(transactions_path)
                .with_context(|| format!("cannot open {}", transactions_path.display()))?;

            let disputed_ids = reader
                .fetch_disputed_ids()
                .with_context(|| format!("cannot read {}", transactions_path.display()))?;

            let engine = PaymentsEngine::new(MemoryStore::only(disputed_ids));
            PaymentProcessingPipeline::new(reader, accounts_writer, engine).run()?;
        }
    }
    Ok(())
}
