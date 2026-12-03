use std::collections::HashMap;

use crate::domain::account::Account;
use crate::domain::error::TxError;
use crate::domain::transaction::{DepositState, DisputeAction, StoredDeposit, Transaction};
use crate::domain::tx_store::TxStore;
use crate::domain::types::{Amount, ClientId, TxId};

/// Applies transactions to client accounts.
pub struct PaymentsEngine<S: TxStore> {
    accounts: HashMap<ClientId, Account>,
    store: S,
}

impl<S: TxStore> PaymentsEngine<S> {
    pub fn new(store: S) -> Self {
        Self {
            accounts: HashMap::new(),
            store,
        }
    }

    /// Applies one transaction, or rejects it and leaves all state as it was.
    pub fn process(&mut self, transaction: Transaction) -> Result<(), TxError> {
        match transaction {
            Transaction::Deposit { client, tx, amount } => {
                self.deposit(client, tx, Amount::from(amount))
            }
            Transaction::Withdrawal { client, tx, amount } => {
                self.withdraw(client, tx, Amount::from(amount))
            }
            Transaction::Dispute { client, tx } => self.dispute(client, tx),
            Transaction::Resolve { client, tx } => self.resolve(client, tx),
            Transaction::Chargeback { client, tx } => self.chargeback(client, tx),
        }
    }

    pub fn accounts(&self) -> impl Iterator<Item = (&ClientId, &Account)> {
        self.accounts.iter()
    }

    fn deposit(&mut self, client: ClientId, tx: TxId, amount: Amount) -> Result<(), TxError> {
        let account = self.accounts.entry(client).or_default();
        if account.locked() {
            return Err(TxError::AccountLocked { client, tx });
        }

        let new_available = account
            .available()
            .checked_add(amount)
            .ok_or(TxError::Overflow { tx })?;

        check_total_fits(new_available, account.held(), tx)?;
        let settled_deposit = StoredDeposit {
            client,
            amount,
            state: DepositState::Settled,
        };

        self.store
            .insert(tx, settled_deposit)
            .map_err(|_| TxError::DuplicateTx { tx })?;
        account.set_available(new_available);
        Ok(())
    }

    fn withdraw(&mut self, client: ClientId, tx: TxId, amount: Amount) -> Result<(), TxError> {
        let account = self.accounts.entry(client).or_default();
        if account.locked() {
            return Err(TxError::AccountLocked { client, tx });
        }
        if account.available() < amount {
            return Err(TxError::InsufficientFunds { client, tx });
        }

        let new_available = account
            .available()
            .checked_sub(amount)
            .ok_or(TxError::Overflow { tx })?;

        check_total_fits(new_available, account.held(), tx)?;
        account.set_available(new_available);
        Ok(())
    }

    fn dispute(&mut self, client: ClientId, tx: TxId) -> Result<(), TxError> {
        let (account, deposit) =
            self.find_account_and_deposit(client, tx, DisputeAction::Dispute)?;

        let new_available = account
            .available()
            .checked_sub(deposit.amount)
            .ok_or(TxError::Overflow { tx })?;

        let new_held = account
            .held()
            .checked_add(deposit.amount)
            .ok_or(TxError::Overflow { tx })?;

        check_total_fits(new_available, new_held, tx)?;
        account.set_available(new_available);
        account.set_held(new_held);
        deposit.state = DepositState::Disputed;
        Ok(())
    }

    fn resolve(&mut self, client: ClientId, tx: TxId) -> Result<(), TxError> {
        let (account, deposit) =
            self.find_account_and_deposit(client, tx, DisputeAction::Resolve)?;

        let new_held = account
            .held()
            .checked_sub(deposit.amount)
            .ok_or(TxError::Overflow { tx })?;

        let new_available = account
            .available()
            .checked_add(deposit.amount)
            .ok_or(TxError::Overflow { tx })?;

        check_total_fits(new_available, new_held, tx)?;
        account.set_held(new_held);
        account.set_available(new_available);
        deposit.state = DepositState::Settled;
        Ok(())
    }

    fn chargeback(&mut self, client: ClientId, tx: TxId) -> Result<(), TxError> {
        let (account, deposit) =
            self.find_account_and_deposit(client, tx, DisputeAction::Chargeback)?;

        let new_held = account
            .held()
            .checked_sub(deposit.amount)
            .ok_or(TxError::Overflow { tx })?;

        check_total_fits(account.available(), new_held, tx)?;
        account.set_held(new_held);
        account.lock();
        deposit.state = DepositState::ChargedBack;
        Ok(())
    }

    /// Finds deposit `tx` and its account, if `client` owns it and `action` fits its state.
    fn find_account_and_deposit(
        &mut self,
        client: ClientId,
        tx: TxId,
        action: DisputeAction,
    ) -> Result<(&mut Account, &mut StoredDeposit), TxError> {
        let deposit = self.store.get_mut(tx).ok_or(TxError::UnknownTx { tx })?;
        if deposit.client != client {
            return Err(TxError::ClientMismatch { tx, client });
        }
        if deposit.state != action.required_state() {
            let state = deposit.state;
            return Err(TxError::InvalidState { tx, state, action });
        }

        let account = self
            .accounts
            .get_mut(&client)
            .ok_or(TxError::UnknownTx { tx })?;

        Ok((account, deposit))
    }
}

/// Checks that an account with these balances has a total that fits, so `Account::total` can't fail.
fn check_total_fits(available: Amount, held: Amount, tx: TxId) -> Result<(), TxError> {
    match available.checked_add(held) {
        Some(_) => Ok(()),
        None => Err(TxError::Overflow { tx }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::memory_store::MemoryStore;

    const MAX_AMOUNT_TEXT: &str = "79228162514264337593543950335";

    fn create_deposit(client: u16, tx: u32, amount_text: &str) -> Transaction {
        Transaction::Deposit {
            client: ClientId(client),
            tx: TxId(tx),
            amount: amount_text.parse().unwrap(),
        }
    }

    fn create_withdrawal(client: u16, tx: u32, amount_text: &str) -> Transaction {
        Transaction::Withdrawal {
            client: ClientId(client),
            tx: TxId(tx),
            amount: amount_text.parse().unwrap(),
        }
    }

    fn create_dispute(client: u16, tx: u32) -> Transaction {
        Transaction::Dispute {
            client: ClientId(client),
            tx: TxId(tx),
        }
    }

    fn create_resolve(client: u16, tx: u32) -> Transaction {
        Transaction::Resolve {
            client: ClientId(client),
            tx: TxId(tx),
        }
    }

    fn create_chargeback(client: u16, tx: u32) -> Transaction {
        Transaction::Chargeback {
            client: ClientId(client),
            tx: TxId(tx),
        }
    }

    /// Engine after processing `transactions` in order, ignoring rejected ones.
    fn process_transactions(transactions: &[Transaction]) -> PaymentsEngine<MemoryStore> {
        let mut engine = PaymentsEngine::new(MemoryStore::default());
        for transaction in transactions {
            let _ = engine.process(*transaction);
        }
        engine
    }

    fn find_account(engine: &PaymentsEngine<MemoryStore>, client: u16) -> Option<&Account> {
        engine
            .accounts()
            .find(|(client_id, _)| **client_id == ClientId(client))
            .map(|(_, account)| account)
    }

    /// The client's account as an output row without the client: "available,held,total,locked".
    fn find_and_format_account_row(engine: &PaymentsEngine<MemoryStore>, client: u16) -> String {
        let account = find_account(engine, client).expect("account exists");
        format!(
            "{},{},{},{}",
            account.available(),
            account.held(),
            account.total(),
            account.locked()
        )
    }

    #[test]
    fn deposit_credits_available_and_total() {
        let engine = process_transactions(&[create_deposit(1, 1, "1.5")]);

        assert_eq!(find_and_format_account_row(&engine, 1), "1.5,0,1.5,false");
    }

    #[test]
    fn withdrawal_debits_available_and_total() {
        let engine =
            process_transactions(&[create_deposit(1, 1, "10"), create_withdrawal(1, 2, "2.5")]);

        assert_eq!(find_and_format_account_row(&engine, 1), "7.5,0,7.5,false");
    }

    #[test]
    fn dispute_moves_funds_to_held_and_keeps_total() {
        let engine = process_transactions(&[
            create_deposit(1, 1, "10"),
            create_deposit(1, 2, "3"),
            create_dispute(1, 1),
        ]);

        assert_eq!(find_and_format_account_row(&engine, 1), "3,10,13,false");
    }

    #[test]
    fn resolve_moves_held_funds_back_to_available() {
        let engine = process_transactions(&[
            create_deposit(1, 1, "10"),
            create_dispute(1, 1),
            create_resolve(1, 1),
        ]);

        assert_eq!(find_and_format_account_row(&engine, 1), "10,0,10,false");
    }

    #[test]
    fn chargeback_removes_held_funds_and_locks_account() {
        let engine = process_transactions(&[
            create_deposit(1, 1, "10"),
            create_deposit(1, 2, "3"),
            create_dispute(1, 1),
            create_chargeback(1, 1),
        ]);

        assert_eq!(find_and_format_account_row(&engine, 1), "3,0,3,true");
    }

    #[test]
    fn task_example_gives_the_expected_accounts() {
        let engine = process_transactions(&[
            create_deposit(1, 1, "1.0"),
            create_deposit(2, 2, "2.0"),
            create_deposit(1, 3, "2.0"),
            create_withdrawal(1, 4, "1.5"),
            create_withdrawal(2, 5, "3.0"),
        ]);

        assert_eq!(find_and_format_account_row(&engine, 1), "1.5,0,1.5,false");
        assert_eq!(find_and_format_account_row(&engine, 2), "2,0,2,false");
    }

    #[test]
    fn withdrawal_by_new_client_creates_an_empty_account() {
        let engine = process_transactions(&[create_withdrawal(1, 1, "5")]);

        assert_eq!(find_and_format_account_row(&engine, 1), "0,0,0,false");
    }

    #[test]
    fn dispute_on_unknown_tx_is_ignored_and_creates_no_account() {
        let mut engine = process_transactions(&[create_deposit(1, 1, "10")]);

        let dispute_result = engine.process(create_dispute(2, 99));

        assert_eq!(dispute_result, Err(TxError::UnknownTx { tx: TxId(99) }));
        assert_eq!(find_and_format_account_row(&engine, 1), "10,0,10,false");
        assert!(find_account(&engine, 2).is_none());
    }

    #[test]
    fn dispute_on_withdrawal_is_ignored() {
        let mut engine =
            process_transactions(&[create_deposit(1, 1, "10"), create_withdrawal(1, 2, "4")]);

        let dispute_result = engine.process(create_dispute(1, 2));

        assert_eq!(dispute_result, Err(TxError::UnknownTx { tx: TxId(2) }));
        assert_eq!(find_and_format_account_row(&engine, 1), "6,0,6,false");
    }

    #[test]
    fn dispute_on_another_clients_deposit_is_ignored() {
        let mut engine =
            process_transactions(&[create_deposit(1, 1, "10"), create_deposit(2, 2, "5")]);

        let dispute_result = engine.process(create_dispute(2, 1));

        let expected_error = TxError::ClientMismatch {
            tx: TxId(1),
            client: ClientId(2),
        };

        assert_eq!(dispute_result, Err(expected_error));
        assert_eq!(find_and_format_account_row(&engine, 1), "10,0,10,false");
        assert_eq!(find_and_format_account_row(&engine, 2), "5,0,5,false");
    }

    #[test]
    fn resolve_on_undisputed_deposit_is_ignored() {
        let mut engine = process_transactions(&[create_deposit(1, 1, "10")]);

        let resolve_result = engine.process(create_resolve(1, 1));

        let expected_error = TxError::InvalidState {
            tx: TxId(1),
            state: DepositState::Settled,
            action: DisputeAction::Resolve,
        };

        assert_eq!(resolve_result, Err(expected_error));
        assert_eq!(find_and_format_account_row(&engine, 1), "10,0,10,false");
    }

    #[test]
    fn chargeback_on_undisputed_deposit_is_ignored() {
        let mut engine = process_transactions(&[create_deposit(1, 1, "10")]);

        let chargeback_result = engine.process(create_chargeback(1, 1));

        let expected_error = TxError::InvalidState {
            tx: TxId(1),
            state: DepositState::Settled,
            action: DisputeAction::Chargeback,
        };

        assert_eq!(chargeback_result, Err(expected_error));
        assert_eq!(find_and_format_account_row(&engine, 1), "10,0,10,false");
    }

    #[test]
    fn second_dispute_on_disputed_deposit_is_ignored() {
        let mut engine = process_transactions(&[create_deposit(1, 1, "10"), create_dispute(1, 1)]);

        let second_dispute_result = engine.process(create_dispute(1, 1));

        let expected_error = TxError::InvalidState {
            tx: TxId(1),
            state: DepositState::Disputed,
            action: DisputeAction::Dispute,
        };

        assert_eq!(second_dispute_result, Err(expected_error));
        assert_eq!(find_and_format_account_row(&engine, 1), "0,10,10,false");
    }

    #[test]
    fn resolved_deposit_can_be_disputed_again() {
        let engine = process_transactions(&[
            create_deposit(1, 1, "10"),
            create_dispute(1, 1),
            create_resolve(1, 1),
            create_dispute(1, 1),
        ]);

        assert_eq!(find_and_format_account_row(&engine, 1), "0,10,10,false");
    }

    #[test]
    fn charged_back_deposit_ignores_every_further_dispute_action() {
        let mut engine = process_transactions(&[
            create_deposit(1, 1, "10"),
            create_deposit(1, 2, "3"),
            create_dispute(1, 1),
            create_chargeback(1, 1),
        ]);

        for (transaction, action) in [
            (create_dispute(1, 1), DisputeAction::Dispute),
            (create_resolve(1, 1), DisputeAction::Resolve),
            (create_chargeback(1, 1), DisputeAction::Chargeback),
        ] {
            let expected_error = TxError::InvalidState {
                tx: TxId(1),
                state: DepositState::ChargedBack,
                action,
            };

            assert_eq!(engine.process(transaction), Err(expected_error));
        }
        assert_eq!(find_and_format_account_row(&engine, 1), "3,0,3,true");
    }

    #[test]
    fn locked_account_rejects_deposits_and_withdrawals() {
        let mut engine = process_transactions(&[
            create_deposit(1, 1, "10"),
            create_deposit(1, 2, "3"),
            create_dispute(1, 1),
            create_chargeback(1, 1),
        ]);

        let deposit_result = engine.process(create_deposit(1, 3, "5"));
        let withdrawal_result = engine.process(create_withdrawal(1, 4, "1"));

        let expected_deposit_error = TxError::AccountLocked {
            client: ClientId(1),
            tx: TxId(3),
        };

        let expected_withdrawal_error = TxError::AccountLocked {
            client: ClientId(1),
            tx: TxId(4),
        };

        assert_eq!(deposit_result, Err(expected_deposit_error));
        assert_eq!(withdrawal_result, Err(expected_withdrawal_error));
        assert_eq!(find_and_format_account_row(&engine, 1), "3,0,3,true");
    }

    #[test]
    fn locked_account_still_processes_dispute_actions_on_other_deposits() {
        let mut engine = process_transactions(&[
            create_deposit(1, 1, "10"),
            create_deposit(1, 2, "3"),
            create_deposit(1, 3, "2"),
            create_dispute(1, 1),
            create_chargeback(1, 1),
        ]);

        assert_eq!(engine.process(create_dispute(1, 2)), Ok(()));
        assert_eq!(find_and_format_account_row(&engine, 1), "2,3,5,true");
        assert_eq!(engine.process(create_resolve(1, 2)), Ok(()));
        assert_eq!(find_and_format_account_row(&engine, 1), "5,0,5,true");
        assert_eq!(engine.process(create_dispute(1, 3)), Ok(()));
        assert_eq!(engine.process(create_chargeback(1, 3)), Ok(()));
        assert_eq!(find_and_format_account_row(&engine, 1), "3,0,3,true");
    }

    #[test]
    fn withdrawal_larger_than_available_changes_nothing() {
        let mut engine = process_transactions(&[create_deposit(1, 1, "10")]);

        let withdrawal_result = engine.process(create_withdrawal(1, 2, "10.0001"));

        let expected_error = TxError::InsufficientFunds {
            client: ClientId(1),
            tx: TxId(2),
        };

        assert_eq!(withdrawal_result, Err(expected_error));
        assert_eq!(find_and_format_account_row(&engine, 1), "10,0,10,false");
    }

    #[test]
    fn withdrawal_of_exactly_available_succeeds() {
        let engine =
            process_transactions(&[create_deposit(1, 1, "10"), create_withdrawal(1, 2, "10")]);

        assert_eq!(find_and_format_account_row(&engine, 1), "0,0,0,false");
    }

    #[test]
    fn dispute_after_withdrawal_makes_available_negative() {
        let engine = process_transactions(&[
            create_deposit(1, 1, "10"),
            create_withdrawal(1, 2, "10"),
            create_dispute(1, 1),
        ]);

        assert_eq!(find_and_format_account_row(&engine, 1), "-10,10,0,false");
    }

    #[test]
    fn duplicate_deposit_id_is_rejected_and_not_credited() {
        let mut engine = process_transactions(&[create_deposit(1, 1, "10")]);

        let duplicate_result = engine.process(create_deposit(1, 1, "5"));

        assert_eq!(duplicate_result, Err(TxError::DuplicateTx { tx: TxId(1) }));
        assert_eq!(find_and_format_account_row(&engine, 1), "10,0,10,false");
    }

    #[test]
    fn deposit_overflowing_available_is_rejected() {
        let mut engine = process_transactions(&[create_deposit(1, 1, MAX_AMOUNT_TEXT)]);

        let overflow_result = engine.process(create_deposit(1, 2, "1"));

        assert_eq!(overflow_result, Err(TxError::Overflow { tx: TxId(2) }));
        let expected_row = format!("{MAX_AMOUNT_TEXT},0,{MAX_AMOUNT_TEXT},false");
        assert_eq!(find_and_format_account_row(&engine, 1), expected_row);
    }

    #[test]
    fn dispute_that_would_overflow_the_total_is_rejected() {
        // `Decimal` rounds MAX + 0.4 and MAX - 0.4 back to MAX, so each dispute adds 0.4 to
        // `held` without lowering `available`. The second one would push the total past MAX.
        let mut engine = process_transactions(&[
            create_deposit(1, 1, MAX_AMOUNT_TEXT),
            create_deposit(1, 2, "0.4"),
            create_deposit(1, 3, "0.4"),
            create_dispute(1, 2),
        ]);

        let dispute_result = engine.process(create_dispute(1, 3));

        assert_eq!(dispute_result, Err(TxError::Overflow { tx: TxId(3) }));
        let expected_row = format!("{MAX_AMOUNT_TEXT},0.4,{MAX_AMOUNT_TEXT},false");
        assert_eq!(find_and_format_account_row(&engine, 1), expected_row);
    }

    #[test]
    fn deposit_overflowing_total_is_rejected_and_not_stored() {
        let mut engine =
            process_transactions(&[create_deposit(1, 1, MAX_AMOUNT_TEXT), create_dispute(1, 1)]);

        let overflow_result = engine.process(create_deposit(1, 2, "1"));
        let dispute_result = engine.process(create_dispute(1, 2));

        assert_eq!(overflow_result, Err(TxError::Overflow { tx: TxId(2) }));
        assert_eq!(dispute_result, Err(TxError::UnknownTx { tx: TxId(2) }));
        let expected_row = format!("0,{MAX_AMOUNT_TEXT},{MAX_AMOUNT_TEXT},false");
        assert_eq!(find_and_format_account_row(&engine, 1), expected_row);
    }
}
