use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};

use crate::domain::transaction::StoredDeposit;
use crate::domain::tx_store::{DuplicateTx, TxStore};
use crate::domain::types::TxId;

/// In-memory `TxStore` that keeps every deposit, or only the IDs given to `only`.
#[derive(Debug, Default)]
pub struct MemoryStore {
    kept_tx_ids: Option<HashSet<TxId>>,
    deposits: HashMap<TxId, StoredDeposit>,
}

impl MemoryStore {
    /// Store that keeps only the deposits with these IDs.
    pub fn only(kept_tx_ids: HashSet<TxId>) -> Self {
        Self {
            kept_tx_ids: Some(kept_tx_ids),
            deposits: HashMap::new(),
        }
    }
}

impl TxStore for MemoryStore {
    fn insert(&mut self, tx: TxId, deposit: StoredDeposit) -> Result<(), DuplicateTx> {
        let Entry::Vacant(vacant_entry) = self.deposits.entry(tx) else {
            return Err(DuplicateTx);
        };

        let is_kept = self
            .kept_tx_ids
            .as_ref()
            .is_none_or(|kept_tx_ids| kept_tx_ids.contains(&tx));

        if is_kept {
            vacant_entry.insert(deposit);
        }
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
    fn store_without_filter_keeps_every_deposit() {
        let mut memory_store = MemoryStore::default();

        memory_store
            .insert(TxId(1), create_settled_deposit("1"))
            .unwrap();
        memory_store
            .insert(TxId(2), create_settled_deposit("2"))
            .unwrap();

        assert_eq!(
            memory_store.get_mut(TxId(1)),
            Some(&mut create_settled_deposit("1"))
        );
        assert_eq!(
            memory_store.get_mut(TxId(2)),
            Some(&mut create_settled_deposit("2"))
        );
    }

    #[test]
    fn filtered_store_keeps_only_listed_ids() {
        let mut memory_store = MemoryStore::only(HashSet::from([TxId(1)]));

        memory_store
            .insert(TxId(1), create_settled_deposit("1"))
            .unwrap();
        memory_store
            .insert(TxId(2), create_settled_deposit("2"))
            .unwrap();

        assert!(memory_store.get_mut(TxId(1)).is_some());
        assert_eq!(memory_store.get_mut(TxId(2)), None);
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

        assert_eq!(duplicate_insert_result, Err(DuplicateTx));
        assert_eq!(
            memory_store.get_mut(TxId(1)),
            Some(&mut disputed_deposit.clone())
        );
    }
}
