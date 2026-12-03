use std::io::{self, Write};

use csv::{Writer, WriterBuilder};
use serde::Serialize;

use crate::domain::account::Account;
use crate::domain::types::ClientId;
use crate::errors::WriteError;
use crate::pipeline::AccountsWriter;

/// Writes accounts as CSV: `client,available,held,total,locked`.
pub struct CsvAccountsWriter<W: Write> {
    csv_writer: Writer<W>,
}

impl<W: Write> CsvAccountsWriter<W> {
    /// Column names of the output, written even when there are no accounts.
    const HEADER: [&str; 5] = ["client", "available", "held", "total", "locked"];

    pub fn new(output: W) -> Self {
        Self {
            csv_writer: WriterBuilder::new().has_headers(false).from_writer(output),
        }
    }
}

impl<W: Write> AccountsWriter for CsvAccountsWriter<W> {
    fn write<'a>(
        &mut self,
        accounts: impl Iterator<Item = (&'a ClientId, &'a Account)>,
    ) -> Result<(), WriteError> {
        self.csv_writer
            .write_record(Self::HEADER)
            .map_err(io::Error::from)?;
        for (client, account) in accounts {
            let account_row = AccountRow::from_account(*client, account);
            self.csv_writer
                .serialize(account_row)
                .map_err(io::Error::from)?;
        }
        self.csv_writer.flush()?;
        Ok(())
    }
}

/// One output row. Amounts are already formatted by `Amount`'s `Display`.
#[derive(Serialize)]
struct AccountRow {
    client: u16,
    available: String,
    held: String,
    total: String,
    locked: bool,
}

impl AccountRow {
    fn from_account(client: ClientId, account: &Account) -> Self {
        Self {
            client: client.0,
            available: account.available().to_string(),
            held: account.held().to_string(),
            total: account.total().to_string(),
            locked: account.locked(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_accounts(accounts: &[(ClientId, Account)]) -> String {
        let mut csv_output = Vec::new();
        CsvAccountsWriter::new(&mut csv_output)
            .write(accounts.iter().map(|(client, account)| (client, account)))
            .unwrap();
        String::from_utf8(csv_output).unwrap()
    }

    fn create_account(available_text: &str, held_text: &str, locked: bool) -> Account {
        let mut account = Account::default();
        account.set_available(available_text.parse().unwrap());
        account.set_held(held_text.parse().unwrap());
        if locked {
            account.lock();
        }
        account
    }

    #[test]
    fn writes_header_and_one_row_per_account() {
        let csv_output = write_accounts(&[
            (ClientId(1), create_account("1.5", "0", false)),
            (ClientId(2), create_account("2.0000", "0.1234", true)),
        ]);

        let expected_output = "client,available,held,total,locked\n\
                               1,1.5,0,1.5,false\n\
                               2,2,0.1234,2.1234,true\n";

        assert_eq!(csv_output, expected_output);
    }

    #[test]
    fn negative_available_keeps_its_sign() {
        let csv_output = write_accounts(&[(ClientId(1), create_account("-10", "10", false))]);

        let expected_output = "client,available,held,total,locked\n1,-10,10,0,false\n";
        assert_eq!(csv_output, expected_output);
    }
}
