use crate::domain::account::Account;
use crate::domain::engine::PaymentsEngine;
use crate::domain::transaction::Transaction;
use crate::domain::tx_store::TxStore;
use crate::domain::types::ClientId;
use crate::errors::{PipelineError, ReadError, WriteError};

/// Source of transactions, read in order.
pub trait TransactionReader {
    fn transactions(
        self,
    ) -> Result<impl Iterator<Item = Result<Transaction, ReadError>>, ReadError>;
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

        for parsed_row in reader.transactions()? {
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
    use std::io;

    use super::*;
    use crate::domain::types::TxId;
    use crate::storage::memory_store::MemoryStore;

    /// Reader that yields a fixed list of parsed rows.
    struct ParsedRowsReader {
        parsed_rows: Vec<Result<Transaction, ReadError>>,
    }

    impl TransactionReader for ParsedRowsReader {
        fn transactions(
            self,
        ) -> Result<impl Iterator<Item = Result<Transaction, ReadError>>, ReadError> {
            Ok(self.parsed_rows.into_iter())
        }
    }

    type WrittenAccounts = Vec<(ClientId, Account)>;

    /// Writer that records the accounts it receives; `None` until `write` is called.
    struct RecordingWriter<'a> {
        written_accounts: &'a mut Option<WrittenAccounts>,
    }

    impl AccountsWriter for RecordingWriter<'_> {
        fn write<'a>(
            &mut self,
            accounts: impl Iterator<Item = (&'a ClientId, &'a Account)>,
        ) -> Result<(), WriteError> {
            let accounts = accounts
                .map(|(client, account)| (*client, account.clone()))
                .collect();

            *self.written_accounts = Some(accounts);
            Ok(())
        }
    }

    fn create_deposit(tx: u32, amount_text: &str) -> Result<Transaction, ReadError> {
        Ok(Transaction::Deposit {
            client: ClientId(1),
            tx: TxId(tx),
            amount: amount_text.parse().unwrap(),
        })
    }

    fn create_withdrawal(tx: u32, amount_text: &str) -> Result<Transaction, ReadError> {
        Ok(Transaction::Withdrawal {
            client: ClientId(1),
            tx: TxId(tx),
            amount: amount_text.parse().unwrap(),
        })
    }

    fn create_bad_row() -> Result<Transaction, ReadError> {
        Err(ReadError::BadRow {
            line: 3,
            reason: "unknown type".to_string(),
        })
    }

    /// Runs a pipeline over `parsed_rows` and returns its result and the written accounts.
    fn run_pipeline(
        parsed_rows: Vec<Result<Transaction, ReadError>>,
    ) -> (Result<(), PipelineError>, Option<WrittenAccounts>) {
        let mut written_accounts = None;
        let reader = ParsedRowsReader { parsed_rows };

        let writer = RecordingWriter {
            written_accounts: &mut written_accounts,
        };

        let engine = PaymentsEngine::new(MemoryStore::default());
        let run_result = PaymentProcessingPipeline::new(reader, writer, engine).run();
        (run_result, written_accounts)
    }

    fn format_available(written_accounts: &WrittenAccounts) -> Vec<(u16, String)> {
        written_accounts
            .iter()
            .map(|(client, account)| (client.0, account.available().to_string()))
            .collect()
    }

    #[test]
    fn bad_row_is_skipped_and_later_rows_are_applied() {
        let (run_result, written_accounts) = run_pipeline(vec![
            create_deposit(1, "10"),
            create_bad_row(),
            create_deposit(2, "5"),
        ]);

        assert!(run_result.is_ok());
        let written_accounts = written_accounts.expect("accounts written");
        assert_eq!(format_available(&written_accounts), [(1, "15".to_string())]);
    }

    #[test]
    fn io_error_stops_the_run_before_writing() {
        let (run_result, written_accounts) = run_pipeline(vec![
            create_deposit(1, "10"),
            Err(ReadError::Io(io::Error::other("connection reset"))),
            create_deposit(2, "5"),
        ]);

        assert!(matches!(
            run_result,
            Err(PipelineError::Read(ReadError::Io(_)))
        ));
        assert!(written_accounts.is_none());
    }

    #[test]
    fn rejected_transaction_does_not_stop_the_run() {
        let (run_result, written_accounts) = run_pipeline(vec![
            create_deposit(1, "10"),
            create_withdrawal(2, "50"),
            create_deposit(3, "5"),
        ]);

        assert!(run_result.is_ok());
        let written_accounts = written_accounts.expect("accounts written");
        assert_eq!(format_available(&written_accounts), [(1, "15".to_string())]);
    }
}
