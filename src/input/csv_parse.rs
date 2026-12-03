use std::io::Read;

use csv::{ErrorKind, Position, Reader, ReaderBuilder, StringRecord, Trim};

use crate::domain::transaction::Transaction;
use crate::errors::ReadError;
use crate::input::csv_row::CsvRow;
use crate::input::errors::RowError;

/// Transactions parsed from CSV text, one per row, read lazily from the source.
pub(crate) struct CsvTransactions<R: Read> {
    csv_reader: Reader<R>,
    record: StringRecord,
}

impl<R: Read> CsvTransactions<R> {
    /// Trims the header row; rows may omit the trailing amount column.
    pub(crate) fn new(source: R) -> Self {
        let csv_reader = ReaderBuilder::new()
            .flexible(true)
            .trim(Trim::Headers)
            .from_reader(source);

        Self {
            csv_reader,
            record: StringRecord::new(),
        }
    }

    /// Matches the current record to the header by name; fields stay untrimmed until conversion.
    fn parse_record(&mut self) -> Result<Transaction, ReadError> {
        let headers = self.csv_reader.headers().map_err(create_read_error)?;
        if self.record.len() > headers.len() {
            return Err(self.create_bad_row(RowError::ExtraFields));
        }

        let row: CsvRow<'_> = self
            .record
            .deserialize(Some(headers))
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
