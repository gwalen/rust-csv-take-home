use std::io::Read;

use crate::domain::transaction::Transaction;
use crate::errors::ReadError;
use crate::input::csv_parse::CsvTransactions;
use crate::pipeline::TransactionReader;

/// Reads CSV transactions once from any `Read`: a file, stdin or a TCP stream.
pub struct GenericCsvStreamReader<R: Read> {
    source: R,
}

impl<R: Read> GenericCsvStreamReader<R> {
    pub fn new(source: R) -> Self {
        Self { source }
    }
}

impl<R: Read> TransactionReader for GenericCsvStreamReader<R> {
    fn transactions(
        self,
    ) -> Result<impl Iterator<Item = Result<Transaction, ReadError>>, ReadError> {
        CsvTransactions::new(self.source)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::types::{ClientId, TxAmount, TxId};

    fn read_transactions(csv_text: &str) -> Vec<Result<Transaction, ReadError>> {
        GenericCsvStreamReader::new(csv_text.as_bytes())
            .transactions()
            .unwrap()
            .collect()
    }

    fn create_deposit(client: u16, tx: u32, amount_text: &str) -> Transaction {
        Transaction::Deposit {
            client: ClientId(client),
            tx: TxId(tx),
            amount: amount_text.parse().unwrap(),
        }
    }

    #[test]
    fn rows_with_spaces_around_fields_parse() {
        let transactions =
            read_transactions("type, client, tx, amount\n  deposit ,  1 , 2 ,  1.5 \n");

        assert_eq!(transactions.len(), 1);
        assert_eq!(
            *transactions[0].as_ref().unwrap(),
            create_deposit(1, 2, "1.5")
        );
    }

    #[test]
    fn dispute_parses_with_or_without_the_amount_column() {
        let csv_text = "type,client,tx,amount\ndispute,1,1\ndispute,1,2,\nresolve, 1, 3, \n";

        let transactions = read_transactions(csv_text);

        let expected_transactions = [
            Transaction::Dispute {
                client: ClientId(1),
                tx: TxId(1),
            },
            Transaction::Dispute {
                client: ClientId(1),
                tx: TxId(2),
            },
            Transaction::Resolve {
                client: ClientId(1),
                tx: TxId(3),
            },
        ];

        assert_eq!(transactions.len(), expected_transactions.len());
        for (transaction, expected_transaction) in transactions.iter().zip(expected_transactions) {
            assert_eq!(*transaction.as_ref().unwrap(), expected_transaction);
        }
    }

    #[test]
    fn amount_on_a_dispute_row_is_ignored_even_when_not_a_number() {
        let transactions = read_transactions("type,client,tx,amount\ndispute,1,1,abc\n");

        let expected_dispute = Transaction::Dispute {
            client: ClientId(1),
            tx: TxId(1),
        };

        assert_eq!(*transactions[0].as_ref().unwrap(), expected_dispute);
    }

    #[test]
    fn row_with_more_fields_than_the_header_is_a_bad_row() {
        let transactions = read_transactions("type,client,tx,amount\ndeposit,1,7,10,25\n");

        assert!(matches!(
            transactions[0],
            Err(ReadError::BadRow { line: 2, .. })
        ));
    }

    #[test]
    fn amount_keeps_every_digit() {
        let transactions =
            read_transactions("type,client,tx,amount\ndeposit,1,1,12345678901234.5678\n");

        let Ok(Transaction::Deposit { amount, .. }) = transactions[0] else {
            panic!("expected a deposit, got {:?}", transactions[0]);
        };

        assert_eq!(amount, "12345678901234.5678".parse::<TxAmount>().unwrap());
    }

    #[test]
    fn bad_row_reports_its_line_and_later_rows_still_parse() {
        let csv_text = "type,client,tx,amount\ndeposit,1,1,1\nrefund,1,2,1\ndeposit,1,3,1\n";

        let transactions = read_transactions(csv_text);

        assert_eq!(transactions.len(), 3);
        assert!(matches!(
            transactions[1],
            Err(ReadError::BadRow { line: 3, .. })
        ));
        assert_eq!(
            *transactions[2].as_ref().unwrap(),
            create_deposit(1, 3, "1")
        );
    }

    #[test]
    fn invalid_amount_reports_its_line() {
        let transactions = read_transactions("type,client,tx,amount\ndeposit,1,1,1.23456\n");

        assert!(matches!(
            transactions[0],
            Err(ReadError::BadRow { line: 2, .. })
        ));
    }

    #[test]
    fn header_only_input_yields_no_transactions() {
        assert!(read_transactions("type,client,tx,amount\n").is_empty());
    }
}
