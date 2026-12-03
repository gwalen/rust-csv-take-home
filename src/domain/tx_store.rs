use thiserror::Error;

use crate::domain::transaction::StoredDeposit;
use crate::domain::types::TxId;

/// Past deposits, kept so later rows can dispute them.
pub trait TxStore {
    /// Stores a new deposit, or fails if the ID is already stored.
    /// The store may choose to skip the deposit and still return Ok, so `get_mut` may miss it.
    fn insert(&mut self, tx: TxId, deposit: StoredDeposit) -> Result<(), DuplicateTx>;

    fn get_mut(&mut self, tx: TxId) -> Option<&mut StoredDeposit>;
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("a deposit with this ID is already stored")]
pub struct DuplicateTx;
