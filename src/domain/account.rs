use crate::domain::types::Amount;

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Account {
    available: Amount,
    held: Amount,
    locked: bool,
}

impl Account {
    pub fn available(&self) -> Amount {
        self.available
    }

    pub fn held(&self) -> Amount {
        self.held
    }

    pub fn locked(&self) -> bool {
        self.locked
    }

    pub fn total(&self) -> Amount {
        // Before every balance change, the engine checks that this same
        // `available.checked_add(held)` returns `Some`, so it can't fail here.
        self.available
            .checked_add(self.held)
            .expect("the engine keeps available + held in range")
    }

    pub(crate) fn set_available(&mut self, available: Amount) {
        self.available = available;
    }

    pub(crate) fn set_held(&mut self, held: Amount) {
        self.held = held;
    }

    pub(crate) fn lock(&mut self) {
        self.locked = true;
    }
}
