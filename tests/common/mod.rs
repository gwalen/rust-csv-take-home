use csv::{ReaderBuilder, Trim};
use rust_decimal::Decimal;
use serde::Deserialize;

/// One output row, with amounts compared by value, so `1.5` equals `1.5000`.
#[derive(Debug, PartialEq, Deserialize)]
pub struct AccountRow {
    pub client: u16,
    pub available: Decimal,
    pub held: Decimal,
    pub total: Decimal,
    pub locked: bool,
}

/// Parses an accounts CSV into rows sorted by client.
pub fn parse_accounts_csv(csv_text: &str) -> Vec<AccountRow> {
    let mut account_rows: Vec<AccountRow> = ReaderBuilder::new()
        .trim(Trim::All)
        .from_reader(csv_text.as_bytes())
        .deserialize()
        .collect::<Result<_, _>>()
        .expect("output is a valid accounts CSV");

    account_rows.sort_by_key(|account_row| account_row.client);
    account_rows
}
