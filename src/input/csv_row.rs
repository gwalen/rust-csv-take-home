use serde::Deserialize;

use crate::domain::transaction::Transaction;
use crate::domain::types::{ClientId, TxAmount, TxId};
use crate::input::errors::RowError;

/// One CSV input row, as untrimmed text borrowed from the record.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct CsvRow<'a> {
    #[serde(rename = "type")]
    pub tx_type: &'a str,
    pub client: &'a str,
    pub tx: &'a str,
    pub amount: Option<&'a str>,
}

impl TryFrom<CsvRow<'_>> for Transaction {
    type Error = RowError;

    /// Trims every field; the amount is parsed only for deposits and withdrawals.
    fn try_from(row: CsvRow<'_>) -> Result<Self, Self::Error> {
        let client = ClientId(row.client.trim().parse().map_err(RowError::InvalidClient)?);
        let tx = TxId(row.tx.trim().parse().map_err(RowError::InvalidTx)?);

        let transaction = match row.tx_type.trim() {
            tx_type if tx_type.eq_ignore_ascii_case("deposit") => Transaction::Deposit {
                client,
                tx,
                amount: parse_tx_amount(row.amount)?,
            },
            tx_type if tx_type.eq_ignore_ascii_case("withdrawal") => Transaction::Withdrawal {
                client,
                tx,
                amount: parse_tx_amount(row.amount)?,
            },
            tx_type if tx_type.eq_ignore_ascii_case("dispute") => {
                Transaction::Dispute { client, tx }
            }
            tx_type if tx_type.eq_ignore_ascii_case("resolve") => {
                Transaction::Resolve { client, tx }
            }
            tx_type if tx_type.eq_ignore_ascii_case("chargeback") => {
                Transaction::Chargeback { client, tx }
            }
            unknown_type => return Err(RowError::UnknownType(unknown_type.to_string())),
        };

        Ok(transaction)
    }
}

/// Parses the amount of a deposit or withdrawal row; a blank field counts as missing.
fn parse_tx_amount(amount_text: Option<&str>) -> Result<TxAmount, RowError> {
    let amount_text = amount_text.map(str::trim).unwrap_or_default();
    if amount_text.is_empty() {
        return Err(RowError::MissingAmount);
    }
    Ok(amount_text.parse()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::errors::TxAmountError;

    fn create_row<'a>(tx_type: &'a str, amount_text: Option<&'a str>) -> CsvRow<'a> {
        CsvRow {
            tx_type,
            client: "1",
            tx: "7",
            amount: amount_text,
        }
    }

    #[test]
    fn each_type_converts_to_its_transaction() {
        let client = ClientId(1);
        let tx = TxId(7);
        let amount = "2.5".parse().unwrap();

        let expected_conversions = [
            ("deposit", Transaction::Deposit { client, tx, amount }),
            ("withdrawal", Transaction::Withdrawal { client, tx, amount }),
            ("dispute", Transaction::Dispute { client, tx }),
            ("resolve", Transaction::Resolve { client, tx }),
            ("chargeback", Transaction::Chargeback { client, tx }),
        ];

        for (tx_type, expected_transaction) in expected_conversions {
            let transaction = Transaction::try_from(create_row(tx_type, Some("2.5")));
            assert_eq!(transaction, Ok(expected_transaction));
        }
    }

    #[test]
    fn deposit_and_withdrawal_without_amount_are_rejected() {
        for (tx_type, amount_text) in [("deposit", None), ("withdrawal", Some("  "))] {
            let transaction = Transaction::try_from(create_row(tx_type, amount_text));
            assert_eq!(transaction, Err(RowError::MissingAmount));
        }
    }

    #[test]
    fn invalid_deposit_amount_is_rejected() {
        let transaction = Transaction::try_from(create_row("deposit", Some("-1")));

        let expected_error = RowError::InvalidAmount(TxAmountError::NonPositive);
        assert_eq!(transaction, Err(expected_error));
    }

    #[test]
    fn type_matches_in_any_case() {
        let client = ClientId(1);
        let tx = TxId(7);
        let amount = "2.5".parse().unwrap();

        let expected_conversions = [
            ("Deposit", Transaction::Deposit { client, tx, amount }),
            ("DEPOSIT", Transaction::Deposit { client, tx, amount }),
            ("WITHDRAWAL", Transaction::Withdrawal { client, tx, amount }),
            ("dIsPuTe", Transaction::Dispute { client, tx }),
            ("Resolve", Transaction::Resolve { client, tx }),
            ("ChargeBack", Transaction::Chargeback { client, tx }),
        ];

        for (tx_type, expected_transaction) in expected_conversions {
            let transaction = Transaction::try_from(create_row(tx_type, Some("2.5")));
            assert_eq!(transaction, Ok(expected_transaction));
        }
    }

    #[test]
    fn unknown_type_is_rejected_with_its_original_text() {
        let transaction = Transaction::try_from(create_row("Refund", Some("1")));

        assert_eq!(
            transaction,
            Err(RowError::UnknownType("Refund".to_string()))
        );
    }
}
