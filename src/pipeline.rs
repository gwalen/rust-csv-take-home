use crate::domain::account::Account;
use crate::domain::engine::PaymentsEngine;
use crate::domain::transaction::Transaction;
use crate::domain::tx_store::TxStore;
use crate::domain::types::ClientId;
use crate::errors::{PipelineError, ReadError, WriteError};

/// Source of transactions, read in order.
pub trait TransactionReader {
    fn transactions(self) -> impl Iterator<Item = Result<Transaction, ReadError>>;
}

/// Destination of the final account states.
pub trait AccountsWriter {
    fn write<'a>(
        &mut self,
        accounts: impl Iterator<Item = (&'a ClientId, &'a Account)>,
    ) -> Result<(), WriteError>;
}

/// Runs transactions from a reader through the engine, then writes the accounts.
pub struct PaymentProcessingPipeline<R, W, S: TxStore> {
    reader: R,
    writer: W,
    engine: PaymentsEngine<S>,
}

impl<R: TransactionReader, W: AccountsWriter, S: TxStore> PaymentProcessingPipeline<R, W, S> {
    pub fn new(reader: R, writer: W, engine: PaymentsEngine<S>) -> Self {
        Self {
            reader,
            writer,
            engine,
        }
    }

    pub fn run(self) -> Result<(), PipelineError> {
        let PaymentProcessingPipeline {
            reader,
            mut writer,
            mut engine,
        } = self;

        for parsed_row in reader.transactions() {
            Self::process_row(&mut engine, parsed_row)?;
        }
        writer.write(engine.accounts())?;
        Ok(())
    }

    /// Logs and skips bad rows and rejected transactions; returns read failures.
    fn process_row(
        engine: &mut PaymentsEngine<S>,
        parsed_row: Result<Transaction, ReadError>,
    ) -> Result<(), ReadError> {
        match parsed_row {
            Ok(transaction) => {
                if let Err(tx_error) = engine.process(transaction) {
                    tracing::info!("{tx_error}");
                }
                Ok(())
            }
            Err(ReadError::BadRow { line, reason }) => {
                tracing::warn!(line, "skipped bad row: {reason}");
                Ok(())
            }
            Err(io_error @ ReadError::Io(_)) => Err(io_error),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{self, Read};

    use super::*;
    use crate::input::csv_generic_stream_reader::GenericCsvStreamReader;
    use crate::output::csv_writer::CsvAccountsWriter;
    use crate::storage::memory_store::MemoryStore;

    /// Byte source that always fails to read.
    struct BrokenSource;

    impl Read for BrokenSource {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::other("connection reset"))
        }
    }

    /// Runs a pipeline over CSV bytes and returns its result and the CSV it wrote.
    fn run_pipeline(source: impl Read) -> (Result<(), PipelineError>, String) {
        let mut csv_output = Vec::new();
        let reader = GenericCsvStreamReader::new(source);
        let writer = CsvAccountsWriter::new(&mut csv_output);
        let engine = PaymentsEngine::new(MemoryStore::default());
        let run_result = PaymentProcessingPipeline::new(reader, writer, engine).run();
        (run_result, String::from_utf8(csv_output).unwrap())
    }

    #[test]
    fn bad_row_is_skipped_and_later_rows_are_applied() {
        let csv_text = "type,client,tx,amount\ndeposit,1,1,10\nrefund,1,2,10\ndeposit,1,3,5\n";

        let (run_result, csv_output) = run_pipeline(csv_text.as_bytes());

        assert!(run_result.is_ok());
        assert_eq!(
            csv_output,
            "client,available,held,total,locked\n1,15,0,15,false\n"
        );
    }

    #[test]
    fn io_error_stops_the_run_before_writing() {
        let source = "type,client,tx,amount\ndeposit,1,1,10\n"
            .as_bytes()
            .chain(BrokenSource);

        let (run_result, csv_output) = run_pipeline(source);

        assert!(matches!(
            run_result,
            Err(PipelineError::Read(ReadError::Io(_)))
        ));
        assert!(csv_output.is_empty());
    }

    #[test]
    fn rejected_transaction_does_not_stop_the_run() {
        let csv_text = "type,client,tx,amount\ndeposit,1,1,10\nwithdrawal,1,2,50\ndeposit,1,3,5\n";

        let (run_result, csv_output) = run_pipeline(csv_text.as_bytes());

        assert!(run_result.is_ok());
        assert_eq!(
            csv_output,
            "client,available,held,total,locked\n1,15,0,15,false\n"
        );
    }
}
