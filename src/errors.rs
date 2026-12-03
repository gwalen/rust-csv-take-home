use std::io;

use thiserror::Error;

/// Error from a `TransactionReader`.
#[derive(Debug, Error)]
pub enum ReadError {
    /// One input row is bad; the pipeline logs it and continues.
    #[error("bad row at line {line}: {reason}")]
    BadRow { line: u64, reason: String },

    /// Reading the input failed; the pipeline stops the run.
    #[error("cannot read input")]
    Io(#[from] io::Error),
}

/// Error from an `AccountsWriter`.
#[derive(Debug, Error)]
pub enum WriteError {
    #[error("cannot write accounts")]
    Io(#[from] io::Error),
}

/// Error that stops a `PaymentProcessingPipeline` run.
#[derive(Debug, Error)]
pub enum PipelineError {
    #[error(transparent)]
    Read(#[from] ReadError),

    #[error(transparent)]
    Write(#[from] WriteError),
}
