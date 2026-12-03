use crate::domain::types::{Amount, ClientId, TxAmount, TxId};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transaction {
    Deposit {
        client: ClientId,
        tx: TxId,
        amount: TxAmount,
    },
    Withdrawal {
        client: ClientId,
        tx: TxId,
        amount: TxAmount,
    },
    Dispute {
        client: ClientId,
        tx: TxId,
    },
    Resolve {
        client: ClientId,
        tx: TxId,
    },
    Chargeback {
        client: ClientId,
        tx: TxId,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DepositState {
    Settled,
    Disputed,
    ChargedBack,
}

/// Step of a dispute that acts on a stored deposit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisputeAction {
    Dispute,
    Resolve,
    Chargeback,
}

impl DisputeAction {
    /// State the deposit must be in for this action to apply.
    pub fn required_state(self) -> DepositState {
        match self {
            DisputeAction::Dispute => DepositState::Settled,
            DisputeAction::Resolve | DisputeAction::Chargeback => DepositState::Disputed,
        }
    }
}

/// Deposit kept by a `TxStore` so a later row can dispute it.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredDeposit {
    pub client: ClientId,
    pub amount: Amount,
    pub state: DepositState,
}
