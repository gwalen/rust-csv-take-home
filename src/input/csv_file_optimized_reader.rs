use std::collections::HashSet;
use std::fs::File;
use std::io::{self, ErrorKind, Seek};
use std::path::Path;

use crate::domain::transaction::Transaction;
use crate::domain::types::TxId;
use crate::errors::ReadError;
use crate::input::csv_parse::CsvTransactions;
use crate::pipeline::TransactionReader;

/// Reads CSV transactions from a regular file, which it reads twice.
pub struct FileOptimizedCsvReader {
    transactions_file: File,
}

impl FileOptimizedCsvReader {
    /// Opens the file, which must be a regular file so it can be read twice.
    pub fn open(path: impl AsRef<Path>) -> io::Result<Self> {
        let transactions_file = File::open(path)?;
        if !transactions_file.metadata()?.is_file() {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                "two-pass mode needs a regular file",
            ));
        }
        Ok(Self { transactions_file })
    }

    /// Reads the file and returns the tx IDs that dispute rows point to, skipping bad rows.
    /// Leaves the file at the start for the second pass.
    pub fn fetch_disputed_ids(&self) -> Result<HashSet<TxId>, ReadError> {
        let mut disputed_ids = HashSet::new();
        for parsed_row in CsvTransactions::new(&self.transactions_file) {
            match parsed_row {
                Ok(Transaction::Dispute { tx, .. }) => {
                    disputed_ids.insert(tx);
                }
                Ok(_) | Err(ReadError::BadRow { .. }) => {}
                Err(io_error @ ReadError::Io(_)) => return Err(io_error),
            }
        }
        (&self.transactions_file).rewind()?;
        Ok(disputed_ids)
    }
}

impl TransactionReader for FileOptimizedCsvReader {
    fn transactions(self) -> impl Iterator<Item = Result<Transaction, ReadError>> {
        CsvTransactions::new(self.transactions_file)
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use tempfile::NamedTempFile;

    use super::*;

    #[test]
    fn fetch_disputed_ids_collects_dispute_targets_and_skips_bad_rows() {
        let mut transactions_file = NamedTempFile::new().unwrap();

        let csv_text = "type,client,tx,amount\n\
                        deposit,1,3,10\n\
                        deposit,1,7,5\n\
                        dispute,1,3\n\
                        not a row\n\
                        resolve,1,3\n\
                        dispute,1,7,\n\
                        chargeback,1,7\n";

        transactions_file.write_all(csv_text.as_bytes()).unwrap();

        let csv_file_reader = FileOptimizedCsvReader::open(transactions_file.path()).unwrap();
        let disputed_ids = csv_file_reader.fetch_disputed_ids().unwrap();

        assert_eq!(disputed_ids, HashSet::from([TxId(3), TxId(7)]));
    }
}
