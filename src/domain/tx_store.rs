use thiserror::Error;

use crate::domain::transaction::StoredDeposit;
use crate::domain::types::TxId;

/// Past deposits, kept so later rows can dispute them.
pub trait TxStore {
    /// Stores a new deposit, or fails if the ID is already stored.
    fn insert(&mut self, tx: TxId, deposit: StoredDeposit) -> Result<(), DuplicateTx>;

    fn get_mut(&mut self, tx: TxId) -> Option<&mut StoredDeposit>;
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("a deposit with this ID is already stored")]
pub struct DuplicateTx;
