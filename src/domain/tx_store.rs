use crate::domain::errors::TxStoreError;
use crate::domain::transaction::StoredDeposit;
use crate::domain::types::TxId;

/// Past deposits, kept so later rows can dispute them.
pub trait TxStore {
    /// Stores a new deposit, or fails if the ID is already stored.
    fn insert(&mut self, tx: TxId, deposit: StoredDeposit) -> Result<(), TxStoreError>;

    fn get_mut(&mut self, tx: TxId) -> Option<&mut StoredDeposit>;
}
