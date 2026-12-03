use std::io::Read;

use csv::{ErrorKind, Position, Reader, ReaderBuilder, StringRecord};

use crate::domain::transaction::Transaction;
use crate::errors::ReadError;
use crate::input::csv_row::CsvRow;
use crate::input::errors::RowError;

/// Transactions parsed from CSV text, one per row, read lazily from the source.
pub(crate) struct CsvTransactions<R: Read> {
    csv_reader: Reader<R>,
    headers: StringRecord,
    record: StringRecord,
}

impl<R: Read> CsvTransactions<R> {
    /// Reads and trims the header row; rows may omit the trailing amount column.
    pub(crate) fn new(source: R) -> Result<Self, ReadError> {
        let mut csv_reader = ReaderBuilder::new().flexible(true).from_reader(source);
        let mut headers = csv_reader.headers().map_err(create_read_error)?.clone();
        headers.trim();
        Ok(Self {
            csv_reader,
            headers,
            record: StringRecord::new(),
        })
    }

    /// Parses the current record; fields stay borrowed from it and are trimmed on conversion.
    fn parse_record(&self) -> Result<Transaction, ReadError> {
        if self.record.len() > self.headers.len() {
            return Err(self.create_bad_row(RowError::ExtraFields));
        }

        let row: CsvRow<'_> = self
            .record
            .deserialize(Some(&self.headers))
            .map_err(create_read_error)?;

        Transaction::try_from(row).map_err(|row_error| self.create_bad_row(row_error))
    }

    fn create_bad_row(&self, row_error: RowError) -> ReadError {
        ReadError::BadRow {
            line: self.record.position().map_or(0, Position::line),
            reason: row_error.to_string(),
        }
    }
}

impl<R: Read> Iterator for CsvTransactions<R> {
    type Item = Result<Transaction, ReadError>;

    fn next(&mut self) -> Option<Self::Item> {
        match self.csv_reader.read_record(&mut self.record) {
            Ok(true) => Some(self.parse_record()),
            Ok(false) => None,
            Err(csv_error) => Some(Err(create_read_error(csv_error))),
        }
    }
}

/// I/O failures become `ReadError::Io`; any other CSV error is a bad row.
fn create_read_error(csv_error: csv::Error) -> ReadError {
    let line = csv_error.position().map_or(0, Position::line);
    let reason = csv_error.to_string();
    match csv_error.into_kind() {
        ErrorKind::Io(io_error) => ReadError::Io(io_error),
        _ => ReadError::BadRow { line, reason },
    }
}
