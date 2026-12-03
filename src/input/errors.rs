use std::num::ParseIntError;

use thiserror::Error;

use crate::domain::errors::TxAmountError;

#[derive(Debug, Clone, PartialEq, Error)]
pub enum RowError {
    #[error("row has more fields than the header")]
    ExtraFields,

    #[error("unknown transaction type {0:?}")]
    UnknownType(String),

    #[error("invalid client ID: {0}")]
    InvalidClient(ParseIntError),

    #[error("invalid tx ID: {0}")]
    InvalidTx(ParseIntError),

    #[error("deposit or withdrawal without an amount")]
    MissingAmount,

    #[error(transparent)]
    InvalidAmount(#[from] TxAmountError),
}
