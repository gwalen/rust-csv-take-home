use thiserror::Error;

use crate::domain::transaction::{DepositState, DisputeAction};
use crate::domain::types::{Amount, ClientId, TxId};

/// Reason the engine refused a transaction.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum TxError {
    #[error("{tx:?} rejected: account {client:?} is locked")]
    AccountLocked { client: ClientId, tx: TxId },

    #[error("{tx:?} rejected: account {client:?} has insufficient available funds")]
    InsufficientFunds { client: ClientId, tx: TxId },

    #[error("{tx:?} rejected: a deposit with this ID is already stored")]
    DuplicateTx { tx: TxId },

    #[error("{tx:?} rejected: no stored deposit has this ID")]
    UnknownTx { tx: TxId },

    #[error("{tx:?} rejected: the deposit doesn't belong to client {client:?}")]
    ClientMismatch { tx: TxId, client: ClientId },

    #[error("{tx:?} rejected: {action:?} doesn't apply to a {state:?} deposit")]
    InvalidState {
        tx: TxId,
        state: DepositState,
        action: DisputeAction,
    },

    #[error("{tx:?} rejected: the amount would overflow the account")]
    Overflow { tx: TxId },
}

/// Reason a value is not a valid deposit or withdrawal amount.
#[derive(Debug, Clone, PartialEq, Error)]
pub enum TxAmountError {
    #[error("amount is not an exact decimal number: {0}")]
    Unparsable(rust_decimal::Error),

    #[error("amount must be positive")]
    NonPositive,

    #[error("amount has more than {} decimal places", Amount::MAX_DECIMAL_PLACES)]
    TooPrecise,
}

/// Reason a `TxStore` operation failed.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum TxStoreError {
    #[error("a deposit with this ID is already stored")]
    AlreadyStored,
}
