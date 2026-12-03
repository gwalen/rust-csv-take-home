use std::collections::HashMap;
use std::collections::hash_map::Entry;

use crate::domain::errors::TxStoreError;
use crate::domain::transaction::StoredDeposit;
use crate::domain::tx_store::TxStore;
use crate::domain::types::TxId;

/// In-memory `TxStore` that keeps every deposit.
#[derive(Debug, Default)]
pub struct MemoryStore {
    deposits: HashMap<TxId, StoredDeposit>,
}

impl TxStore for MemoryStore {
    fn insert(&mut self, tx: TxId, deposit: StoredDeposit) -> Result<(), TxStoreError> {
        let Entry::Vacant(vacant_entry) = self.deposits.entry(tx) else {
            return Err(TxStoreError::AlreadyStored);
        };

        vacant_entry.insert(deposit);
        Ok(())
    }

    fn get_mut(&mut self, tx: TxId) -> Option<&mut StoredDeposit> {
        self.deposits.get_mut(&tx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::transaction::DepositState;
    use crate::domain::types::ClientId;

    fn create_settled_deposit(amount_text: &str) -> StoredDeposit {
        StoredDeposit {
            client: ClientId(1),
            amount: amount_text.parse().unwrap(),
            state: DepositState::Settled,
        }
    }

    #[test]
    fn duplicate_id_is_rejected_and_keeps_the_first_deposit() {
        let mut memory_store = MemoryStore::default();

        let disputed_deposit = StoredDeposit {
            state: DepositState::Disputed,
            ..create_settled_deposit("1")
        };

        memory_store
            .insert(TxId(1), disputed_deposit.clone())
            .unwrap();

        let duplicate_insert_result = memory_store.insert(TxId(1), create_settled_deposit("5"));

        assert_eq!(duplicate_insert_result, Err(TxStoreError::AlreadyStored));
        assert_eq!(
            memory_store.get_mut(TxId(1)),
            Some(&mut disputed_deposit.clone())
        );
    }
}
